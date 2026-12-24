//! Video and audio through libVLC 3, loaded at run time from the app folder
//! (`libvlc.dll` + `libvlccore.dll` + `plugins\`), so a missing or broken
//! libVLC only disables video/audio instead of stopping the app.
//!
//! Two video outputs (`Output`):
//!
//! * **Native** (the default in the app, as in the Python app): libVLC draws
//!   the picture itself through Direct3D, on its own threads, into a window
//!   of ours (`libvlc_media_player_set_hwnd`, see `native.rs`). No frame
//!   passes through the app and the UI's repaint rate does not matter.
//! * **Memory** (self-test frame checks, and the "draw video in the app"
//!   compatibility setting): frames come back through libVLC's memory
//!   callbacks ("vmem") as RGBA, scaled by libVLC to fit the SCREEN
//!   (`set_max_size`; 1280 px in light mode) in the same pass that converts
//!   YUV to RGBA: a 1080p film on a 1366x768 laptop costs half the pixels,
//!   a 4K one an eighth, in the conversion, the copy and the texture
//!   upload. egui scales them on the GPU to the window.
//!
//! libVLC's mouse and key handling is off in both: with it off, libVLC 3
//! creates its video windows disabled, so input reaches the app (the Python
//! app's embedded window swallowed it).

use std::ffi::{CStr, CString, c_char, c_int, c_uint, c_void};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::time::Instant;

use eframe::egui::Color32;
use libloading::Library;
use parking_lot::Mutex;
use parking_lot::lock_api::RawMutex as _;

/// How to open a file (see Engine::play).
#[derive(Clone, Default)]
pub struct OpenOpts {
    /// start here (resume / reopen), 0 = the beginning
    pub start_ms: i64,
    /// subtitle files to load, best first (the first one is shown)
    pub subs: Vec<PathBuf>,
    /// e.g. "Windows-1256" for legacy text subtitles (applies to all of `subs`)
    pub sub_encoding: Option<&'static str>,
    /// hardware decoding (DXVA2), libVLC copies frames back to RAM
    pub hw: bool,
    /// cheaper decoding for slow PCs (skip loop filter, hurry up, drop frames)
    pub light: bool,
}

/// Where libVLC puts the picture (see the module docs).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Output {
    /// libVLC's own Direct3D output into this window (an HWND)
    Native(isize),
    /// RGBA frames through the vmem callbacks (`take_frame`)
    Memory,
}

/// An audio or subtitle track; id -1 is "off".
#[derive(Clone, Debug, PartialEq)]
pub struct Track {
    pub id: i32,
    pub name: String,
}

#[repr(C)]
struct TrackDesc {
    id: c_int,
    name: *mut c_char,
    next: *mut TrackDesc,
}

/// libvlc_media_stats_t (libVLC 3)
#[repr(C)]
#[derive(Default)]
struct Stats {
    read_bytes: c_int,
    input_bitrate: f32,
    demux_read_bytes: c_int,
    demux_bitrate: f32,
    demux_corrupted: c_int,
    demux_discontinuity: c_int,
    decoded_video: c_int,
    decoded_audio: c_int,
    displayed_pictures: c_int,
    lost_pictures: c_int,
    played_abuffers: c_int,
    lost_abuffers: c_int,
    sent_packets: c_int,
    sent_bytes: c_int,
    send_bitrate: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Idle,
    Opening,
    Buffering,
    Playing,
    Paused,
    Stopped,
    Ended,
    Error,
}

type Inst = *mut c_void;
type LockCb = unsafe extern "C" fn(*mut c_void, *mut *mut c_void) -> *mut c_void;
type UnlockCb = unsafe extern "C" fn(*mut c_void, *mut c_void, *const *mut c_void);
type DisplayCb = unsafe extern "C" fn(*mut c_void, *mut c_void);
type FormatCb = unsafe extern "C" fn(
    *mut *mut c_void,
    *mut c_char,
    *mut c_uint,
    *mut c_uint,
    *mut c_uint,
    *mut c_uint,
) -> c_uint;
type CleanupCb = unsafe extern "C" fn(*mut c_void);

struct Fns {
    new: unsafe extern "C" fn(c_int, *const *const c_char) -> Inst,
    release: unsafe extern "C" fn(Inst),
    errmsg: unsafe extern "C" fn() -> *const c_char,
    media_new_path: unsafe extern "C" fn(Inst, *const c_char) -> Inst,
    media_release: unsafe extern "C" fn(Inst),
    mp_new: unsafe extern "C" fn(Inst) -> Inst,
    mp_release: unsafe extern "C" fn(Inst),
    mp_set_media: unsafe extern "C" fn(Inst, Inst),
    mp_play: unsafe extern "C" fn(Inst) -> c_int,
    mp_stop: unsafe extern "C" fn(Inst),
    mp_set_pause: unsafe extern "C" fn(Inst, c_int),
    mp_get_state: unsafe extern "C" fn(Inst) -> c_int,
    mp_get_time: unsafe extern "C" fn(Inst) -> i64,
    mp_set_time: unsafe extern "C" fn(Inst, i64),
    mp_get_length: unsafe extern "C" fn(Inst) -> i64,
    mp_set_rate: unsafe extern "C" fn(Inst, f32) -> c_int,
    audio_set_volume: unsafe extern "C" fn(Inst, c_int) -> c_int,
    audio_set_mute: unsafe extern "C" fn(Inst, c_int),
    video_set_callbacks: unsafe extern "C" fn(
        Inst,
        Option<LockCb>,
        Option<UnlockCb>,
        Option<DisplayCb>,
        *mut c_void,
    ),
    video_set_format_callbacks: unsafe extern "C" fn(Inst, Option<FormatCb>, Option<CleanupCb>),
    video_get_size: unsafe extern "C" fn(Inst, c_uint, *mut c_uint, *mut c_uint) -> c_int,
    mp_set_hwnd: unsafe extern "C" fn(Inst, *mut c_void),
    video_set_mouse_input: unsafe extern "C" fn(Inst, c_uint),
    video_set_key_input: unsafe extern "C" fn(Inst, c_uint),
    video_set_aspect_ratio: unsafe extern "C" fn(Inst, *const c_char),
    video_set_crop_geometry: unsafe extern "C" fn(Inst, *const c_char),
    media_add_option: unsafe extern "C" fn(Inst, *const c_char),
    mp_add_slave: unsafe extern "C" fn(Inst, c_int, *const c_char, bool) -> c_int,
    video_track_count: unsafe extern "C" fn(Inst) -> c_int,
    media_get_stats: unsafe extern "C" fn(Inst, *mut Stats) -> c_int,
    track_list_release: unsafe extern "C" fn(*mut TrackDesc),
    audio_tracks: unsafe extern "C" fn(Inst) -> *mut TrackDesc,
    audio_get_track: unsafe extern "C" fn(Inst) -> c_int,
    audio_set_track: unsafe extern "C" fn(Inst, c_int) -> c_int,
    spu_tracks: unsafe extern "C" fn(Inst) -> *mut TrackDesc,
    spu_get: unsafe extern "C" fn(Inst) -> c_int,
    spu_set: unsafe extern "C" fn(Inst, c_int) -> c_int,
    spu_get_delay: unsafe extern "C" fn(Inst) -> i64,
    spu_set_delay: unsafe extern "C" fn(Inst, i64) -> c_int,
}

/// The latest decoded frame for the UI thread: opaque RGBA pixels in egui's
/// own type, so the UI hands them to the texture without another copy (one
/// allocation per frame instead of two; a 4K frame is 33 MB).
#[derive(Default)]
pub struct Frame {
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<Color32>,
}

impl Frame {
    /// The pixels as RGBA bytes.
    pub fn rgba(&self) -> &[u8] {
        // SAFETY: Color32 is repr(C) [u8; 4]; same memory, u8 has no alignment needs
        unsafe { std::slice::from_raw_parts(self.pixels.as_ptr().cast(), self.pixels.len() * 4) }
    }
}

/// Cost of the frames delivered since the current file started (CI
/// measures real-time playback with it).
#[derive(Clone, Copy, Debug, Default, serde::Serialize)]
pub struct Timing {
    /// frames handed to the UI
    pub frames: u64,
    /// libVLC's YUV -> RGBA conversion (+ scaling) into our buffer, lock to unlock
    pub convert_avg_ms: f64,
    pub convert_max_ms: f64,
    /// our copy out of libVLC's buffer, in the display callback
    pub copy_avg_ms: f64,
}

#[derive(Default)]
struct Counters {
    frames: AtomicU64,
    locked_at_ns: AtomicU64,
    convert_ns: AtomicU64,
    convert_max_ns: AtomicU64,
    converted: AtomicU64,
    copy_ns: AtomicU64,
}

/// Shared between the libVLC video threads and the UI.
struct Video {
    /// Guards `buf` from libVLC's lock() to unlock() and while display() reads it.
    raw: parking_lot::RawMutex,
    buf: std::cell::UnsafeCell<Vec<u32>>,
    /// (frame width, height, pitch in bytes, source width, source height)
    dims: Mutex<(u32, u32, u32, u32, u32)>,
    latest: Mutex<Option<Frame>>,
    /// largest frame libVLC may deliver, (width, height) (read when a video starts)
    max_w: AtomicU32,
    max_h: AtomicU32,
    t0: Instant,
    counters: Counters,
    on_frame: Box<dyn Fn() + Send + Sync>,
}

impl Video {
    fn now_ns(&self) -> u64 {
        self.t0.elapsed().as_nanos() as u64
    }
}

// SAFETY: `buf` is only touched between raw.lock() and raw.unlock().
unsafe impl Sync for Video {}

pub struct Engine {
    f: Fns,
    inst: Inst,
    /// Separate media players per output path (libVLC 3 recommends against
    /// toggling `set_hwnd` and `video_set_callbacks` on one player).
    mp_native: Inst,
    mp_memory: Inst,
    /// the current media (kept for its statistics), null when stopped
    media: Inst,
    /// subtitle files to attach once playback runs (see attach_subs),
    /// with whether each is the one to show
    pending_subs: Mutex<Vec<(PathBuf, bool)>>,
    output: Output,
    /// HWND currently attached to `mp_native`, if any
    native_hwnd: isize,
    /// the forced picture shape ("16:9"), None = the video's own
    aspect: Option<String>,
    /// the active crop ratio ("21:9"), None = uncropped (keeps subtitles inside frame)
    crop: Option<String>,
    video: Arc<Video>,
    _lib: Library, // keeps the function pointers above valid; dropped last
}

// SAFETY: libVLC's media player API is thread-safe; the handles are only used
// through `&self`/`&mut self` methods of this struct.
unsafe impl Send for Engine {}

fn lib_path() -> std::path::PathBuf {
    let dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
        .unwrap_or_default();
    if cfg!(windows) {
        dir.join("libvlc.dll")
    } else {
        "libvlc.so.5".into()
    }
}

/// Point libVLC at the bundled `plugins\` folder. Call it first thing in
/// `main`, before any other thread exists: changing the environment while
/// another thread may read it is undefined behaviour.
pub fn set_plugin_path() {
    if cfg!(windows)
        && let Some(dir) = lib_path().parent()
    {
        // SAFETY: main calls this before it starts any thread
        unsafe { std::env::set_var("VLC_PLUGIN_PATH", dir.join("plugins")) };
    }
}

impl Engine {
    /// Load libVLC (after `set_plugin_path`) and create one reusable media
    /// player. `on_frame` is called from a libVLC thread whenever a new frame
    /// is ready (request a repaint).
    pub fn new(on_frame: impl Fn() + Send + Sync + 'static) -> Result<Self, String> {
        let init_t0 = Instant::now();
        let path = lib_path();
        // SAFETY: loading libVLC runs its DLL initialisers, nothing else
        let lib = unsafe { Library::new(&path) }
            .map_err(|e| format!("libVLC not found ({}): {e}", path.display()))?;
        macro_rules! sym {
            ($name:literal) => {
                // SAFETY: the signature matches libvlc 3's public header for this symbol
                *unsafe { lib.get(concat!($name, "\0").as_bytes()) }
                    .map_err(|e| format!("libVLC lacks {}: {e}", $name))?
            };
        }
        let f = Fns {
            new: sym!("libvlc_new"),
            release: sym!("libvlc_release"),
            errmsg: sym!("libvlc_errmsg"),
            media_new_path: sym!("libvlc_media_new_path"),
            media_release: sym!("libvlc_media_release"),
            mp_new: sym!("libvlc_media_player_new"),
            mp_release: sym!("libvlc_media_player_release"),
            mp_set_media: sym!("libvlc_media_player_set_media"),
            mp_play: sym!("libvlc_media_player_play"),
            mp_stop: sym!("libvlc_media_player_stop"),
            mp_set_pause: sym!("libvlc_media_player_set_pause"),
            mp_get_state: sym!("libvlc_media_player_get_state"),
            mp_get_time: sym!("libvlc_media_player_get_time"),
            mp_set_time: sym!("libvlc_media_player_set_time"),
            mp_get_length: sym!("libvlc_media_player_get_length"),
            mp_set_rate: sym!("libvlc_media_player_set_rate"),
            audio_set_volume: sym!("libvlc_audio_set_volume"),
            audio_set_mute: sym!("libvlc_audio_set_mute"),
            video_set_callbacks: sym!("libvlc_video_set_callbacks"),
            video_set_format_callbacks: sym!("libvlc_video_set_format_callbacks"),
            video_get_size: sym!("libvlc_video_get_size"),
            mp_set_hwnd: sym!("libvlc_media_player_set_hwnd"),
            video_set_mouse_input: sym!("libvlc_video_set_mouse_input"),
            video_set_key_input: sym!("libvlc_video_set_key_input"),
            video_set_aspect_ratio: sym!("libvlc_video_set_aspect_ratio"),
            video_set_crop_geometry: sym!("libvlc_video_set_crop_geometry"),
            media_add_option: sym!("libvlc_media_add_option"),
            mp_add_slave: sym!("libvlc_media_player_add_slave"),
            video_track_count: sym!("libvlc_video_get_track_count"),
            media_get_stats: sym!("libvlc_media_get_stats"),
            track_list_release: sym!("libvlc_track_description_list_release"),
            audio_tracks: sym!("libvlc_audio_get_track_description"),
            audio_get_track: sym!("libvlc_audio_get_track"),
            audio_set_track: sym!("libvlc_audio_set_track"),
            spu_tracks: sym!("libvlc_video_get_spu_description"),
            spu_get: sym!("libvlc_video_get_spu"),
            spu_set: sym!("libvlc_video_set_spu"),
            spu_get_delay: sym!("libvlc_video_get_spu_delay"),
            spu_set_delay: sym!("libvlc_video_set_spu_delay"),
        };
        // The lean option set first; the bare one if this build rejects an option.
        // --stats feeds the frame-drop watch (light mode); subtitles next to
        // the video are found by subtitles.rs, not by libVLC's fuzzy match.
        // ONYXVIEW_VLC_ARGS adds options for diagnostics (CI: --aout=adummy, no sound card).
        let extra = std::env::var("ONYXVIEW_VLC_ARGS").unwrap_or_default();
        let mut inst = std::ptr::null_mut();
        for opts in [
            &[
                "--no-video-title-show",
                "--stats",
                "--no-sub-autodetect-file",
                "--no-snapshot-preview",
                "--no-osd",
                "--quiet",
            ][..],
            &["--no-video-title-show"][..],
        ] {
            let c: Vec<CString> = opts
                .iter()
                .copied()
                .chain(extra.split_whitespace())
                .map(|o| CString::new(o).unwrap_or_default())
                .collect();
            let argv: Vec<*const c_char> = c.iter().map(|s| s.as_ptr()).collect();
            // SAFETY: argv holds argc valid C strings that outlive the call
            inst = unsafe { (f.new)(argv.len() as c_int, argv.as_ptr()) };
            if !inst.is_null() {
                break;
            }
        }
        if inst.is_null() {
            return Err(format!(
                "libVLC instance could not be created: {}",
                errmsg(&f)
            ));
        }
        // SAFETY: inst is a live instance
        let mp_memory = unsafe { (f.mp_new)(inst) };
        if mp_memory.is_null() {
            // SAFETY: inst is live and released once
            unsafe { (f.release)(inst) };
            return Err(format!(
                "libVLC media player could not be created: {}",
                errmsg(&f)
            ));
        }
        let video = Arc::new(Video {
            raw: parking_lot::RawMutex::INIT,
            buf: std::cell::UnsafeCell::new(Vec::new()),
            dims: Mutex::new((0, 0, 0, 0, 0)),
            latest: Mutex::new(None),
            max_w: AtomicU32::new(8192),
            max_h: AtomicU32::new(8192),
            t0: Instant::now(),
            counters: Counters::default(),
            on_frame: Box::new(on_frame),
        });
        let opaque = Arc::as_ptr(&video) as *mut c_void;
        // SAFETY: the callbacks only use `opaque`, which `video` keeps alive
        // until Drop has stopped and released the players.
        unsafe {
            (f.video_set_callbacks)(
                mp_memory,
                Some(cb_lock),
                Some(cb_unlock),
                Some(cb_display),
                opaque,
            );
            (f.video_set_format_callbacks)(mp_memory, Some(cb_format), Some(cb_cleanup));
            // the app handles mouse and keys; libVLC 3 then creates its
            // native video windows disabled (input falls through to ours)
            (f.video_set_mouse_input)(mp_memory, 0);
            (f.video_set_key_input)(mp_memory, 0);
        }
        log::debug!(
            "libVLC Engine::new took {} ms",
            init_t0.elapsed().as_millis()
        );
        Ok(Self {
            f,
            inst,
            mp_native: std::ptr::null_mut(),
            mp_memory,
            media: std::ptr::null_mut(),
            pending_subs: Mutex::new(Vec::new()),
            output: Output::Memory,
            native_hwnd: 0,
            aspect: None,
            crop: None,
            video,
            _lib: lib,
        })
    }

    fn mp(&self) -> Inst {
        match self.output {
            Output::Native(_) if !self.mp_native.is_null() => self.mp_native,
            _ => self.mp_memory,
        }
    }

    /// Where the NEXT file's picture goes. Uses separate `libvlc_media_player_t`
    /// handles for Native (Direct3D HWND) and Memory (`vmem` callbacks).
    pub fn set_output(&mut self, out: Output) {
        if out == self.output {
            return;
        }
        self.stop();
        if let Output::Native(hwnd) = out {
            if self.mp_native.is_null() {
                // SAFETY: live instance; released in Drop
                let mp = unsafe { (self.f.mp_new)(self.inst) };
                if mp.is_null() {
                    log::error!(
                        "native media player could not be created: {}",
                        errmsg(&self.f)
                    );
                    return;
                }
                // SAFETY: live player; app handles mouse and keyboard input
                unsafe {
                    (self.f.video_set_mouse_input)(mp, 0);
                    (self.f.video_set_key_input)(mp, 0);
                }
                self.mp_native = mp;
            }
            if self.native_hwnd != hwnd {
                // SAFETY: live native player; hwnd belongs to our VideoHost
                unsafe { (self.f.mp_set_hwnd)(self.mp_native, hwnd as *mut c_void) };
                self.native_hwnd = hwnd;
            }
        }
        self.aspect = None;
        self.crop = None;
        self.output = out;
    }

    pub fn output(&self) -> Output {
        self.output
    }

    /// Force the picture's shape ("16:9": libVLC stretches it to that), or
    /// None for the video's own. Native output only (vmem frames are shaped
    /// by the app); applies at once.
    pub fn set_aspect(&mut self, ratio: Option<&str>) {
        if self.aspect.as_deref() == ratio {
            return;
        }
        let c = ratio.and_then(|r| CString::new(r).ok());
        // SAFETY: live player; NULL = default, else a C string libVLC copies
        unsafe {
            (self.f.video_set_aspect_ratio)(
                self.mp(),
                c.as_ref().map_or(std::ptr::null(), |c| c.as_ptr()),
            )
        };
        self.aspect = ratio.map(String::from);
    }

    /// Crop the native video output inside libVLC ("16:9", "21:9"), or None to
    /// clear. Cropping in libVLC keeps subtitles inside the visible frame instead
    /// of letting a clipped child window cut them off.
    pub fn set_crop(&mut self, geometry: Option<&str>) {
        if self.crop.as_deref() == geometry {
            return;
        }
        let c = geometry.and_then(|g| CString::new(g).ok());
        // SAFETY: live player; NULL = default, else a C string libVLC copies
        unsafe {
            (self.f.video_set_crop_geometry)(
                self.mp(),
                c.as_ref().map_or(std::ptr::null(), |c| c.as_ptr()),
            )
        };
        self.crop = geometry.map(String::from);
    }

    /// Start playing `path` (replaces the current media).
    pub fn play(&mut self, path: &Path, o: &OpenOpts) -> Result<(), String> {
        self.stop();
        self.aspect = None;
        self.crop = None;
        let c = CString::new(path.to_string_lossy().as_bytes())
            .map_err(|_| "path contains NUL".to_string())?;
        // SAFETY: live instance, valid C string
        let media = unsafe { (self.f.media_new_path)(self.inst, c.as_ptr()) };
        if media.is_null() {
            return Err(format!(
                "libVLC could not open the file: {}",
                errmsg(&self.f)
            ));
        }
        // Native output: libVLC's own choice ("any" = D3D11VA straight into
        // the Direct3D 11 output, DXVA2 into Direct3D 9; no copy back to RAM),
        // as VLC itself and the Python app play. vmem: DXVA2, not "any" —
        // libVLC 3's D3D11VA copy-back crashed (access violation) on CI.
        // ONYXVIEW_HW overrides it for diagnostics.
        let default_hw = match self.output {
            Output::Native(_) => "any",
            Output::Memory => "dxva2",
        };
        let hw = match o.hw {
            true => std::env::var("ONYXVIEW_HW").unwrap_or_else(|_| default_hw.into()),
            false => "none".into(),
        };
        let mut opts = vec![format!(":avcodec-hw={hw}")];
        if o.start_ms > 0 {
            opts.push(format!(":start-time={:.3}", o.start_ms as f64 / 1000.0));
        }
        if o.light {
            opts.extend(
                [
                    ":avcodec-skiploopfilter=4",
                    ":avcodec-hurry-up",
                    ":avcodec-fast",
                    ":drop-late-frames",
                    ":skip-frames",
                ]
                .map(String::from),
            );
        }
        if let Some(enc) = o.sub_encoding {
            opts.push(format!(":subsdec-encoding={enc}"));
        }
        for opt in opts {
            let opt = CString::new(opt).unwrap_or_default();
            // SAFETY: live media, valid C string (copied by libVLC)
            unsafe { (self.f.media_add_option)(media, opt.as_ptr()) };
        }
        *self.pending_subs.lock() = o
            .subs
            .iter()
            .enumerate()
            .map(|(i, s)| (s.clone(), i == 0))
            .collect();
        // SAFETY: the player takes its own reference; ours is released in stop()
        let mp = self.mp();
        unsafe { (self.f.mp_set_media)(mp, media) };
        self.media = media;
        // SAFETY: live player
        if unsafe { (self.f.mp_play)(mp) } != 0 {
            let msg = errmsg(&self.f);
            // Detach and release failed media immediately instead of holding it.
            unsafe {
                (self.f.mp_set_media)(mp, std::ptr::null_mut());
                (self.f.media_release)(self.media);
            }
            self.media = std::ptr::null_mut();
            self.pending_subs.lock().clear();
            return Err(format!("libVLC could not play the file: {msg}"));
        }
        Ok(())
    }

    /// Stop and drop the media (blocks until libVLC's threads have stopped).
    pub fn stop(&mut self) {
        let t0 = Instant::now();
        self.stop_player();
        // SAFETY: live player; a null media detaches the current one
        let mp = self.mp();
        unsafe {
            (self.f.mp_set_media)(mp, std::ptr::null_mut());
            if !self.media.is_null() {
                (self.f.media_release)(self.media);
            }
        }
        self.media = std::ptr::null_mut();
        self.pending_subs.lock().clear();
        *self.video.latest.lock() = None;
        *self.video.dims.lock() = (0, 0, 0, 0, 0);
        let c = &self.video.counters;
        for n in [
            &c.frames,
            &c.convert_ns,
            &c.convert_max_ns,
            &c.converted,
            &c.copy_ns,
        ] {
            n.store(0, Ordering::Relaxed);
        }
        let elapsed = t0.elapsed().as_millis();
        if elapsed > 20 {
            log::debug!("libVLC Engine::stop took {elapsed} ms");
        }
    }

    /// libvlc_media_player_stop, which waits for libVLC's threads. With the
    /// native output libVLC's window thread may send a message to our
    /// window (its parent) while it shuts down; when the caller owns that
    /// window (the UI thread) it must keep answering sent messages while it
    /// waits, or both threads wait for each other.
    fn stop_player(&self) {
        let mp = self.mp() as usize;
        if mp == 0 {
            return;
        }
        let stop = self.f.mp_stop;
        if !matches!(self.output, Output::Native(_)) || !cfg!(windows) {
            // SAFETY: live player
            unsafe { stop(mp as Inst) };
            return;
        }
        let done = std::sync::atomic::AtomicBool::new(false);
        std::thread::scope(|s| {
            s.spawn(|| {
                // SAFETY: live player; libVLC's API is thread-safe
                unsafe { stop(mp as Inst) };
                done.store(true, Ordering::Release);
            });
            while !done.load(Ordering::Acquire) {
                answer_sent_messages();
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
        });
    }

    /// What the frames of the current file cost so far.
    pub fn timing(&self) -> Timing {
        let c = &self.video.counters;
        let ms = |ns: u64, n: u64| ns as f64 / 1e6 / n.max(1) as f64;
        let (frames, converted) = (
            c.frames.load(Ordering::Relaxed),
            c.converted.load(Ordering::Relaxed),
        );
        Timing {
            frames,
            convert_avg_ms: ms(c.convert_ns.load(Ordering::Relaxed), converted),
            convert_max_ms: ms(c.convert_max_ns.load(Ordering::Relaxed), 1),
            copy_avg_ms: ms(c.copy_ns.load(Ordering::Relaxed), frames),
        }
    }

    pub fn state(&self) -> State {
        // SAFETY: live player
        match unsafe { (self.f.mp_get_state)(self.mp()) } {
            1 => State::Opening,
            2 => State::Buffering,
            3 => State::Playing,
            4 => State::Paused,
            5 => State::Stopped,
            6 => State::Ended,
            7 => State::Error,
            _ => State::Idle,
        }
    }
    pub fn set_pause(&self, pause: bool) {
        // SAFETY: live player
        unsafe { (self.f.mp_set_pause)(self.mp(), pause as c_int) }
    }
    /// Position in ms (0 when unknown).
    pub fn time(&self) -> i64 {
        // SAFETY: live player
        unsafe { (self.f.mp_get_time)(self.mp()) }.max(0)
    }
    pub fn set_time(&self, ms: i64) {
        // SAFETY: live player
        unsafe { (self.f.mp_set_time)(self.mp(), ms.max(0)) }
    }
    /// Duration in ms (0 when unknown).
    pub fn length(&self) -> i64 {
        // SAFETY: live player
        unsafe { (self.f.mp_get_length)(self.mp()) }.max(0)
    }
    pub fn set_rate(&self, rate: f32) {
        // SAFETY: live player
        unsafe { (self.f.mp_set_rate)(self.mp(), rate) };
    }
    /// 0..=100
    pub fn set_volume(&self, v: i32) {
        // SAFETY: live player
        unsafe { (self.f.audio_set_volume)(self.mp(), v.clamp(0, 100)) };
    }
    pub fn set_mute(&self, mute: bool) {
        // SAFETY: live player
        unsafe { (self.f.audio_set_mute)(self.mp(), mute as c_int) }
    }
    /// The newest frame since the last call, if any.
    pub fn take_frame(&self) -> Option<Frame> {
        self.video.latest.lock().take()
    }
    /// Attach the subtitle files of `play` once the file is playing and its
    /// video track exists; call it while polling until `subs_pending` is
    /// false. Not as media slaves before start: libVLC 3.0.24 ends an MPEG-TS
    /// file at once when a subtitle slave is loaded with it (CI). A file stays
    /// pending until libVLC accepted it; the slave is then added
    /// asynchronously (its track is listed a little later).
    pub fn attach_subs(&self) {
        let mut pending = self.pending_subs.lock();
        if pending.is_empty() || self.state() != State::Playing {
            return;
        }
        let mp = self.mp();
        // SAFETY: live player
        if unsafe { (self.f.video_track_count)(mp) } <= 0 {
            return;
        }
        pending.retain(|(sub, show)| {
            let uri = CString::new(crate::subtitles::file_uri(sub)).unwrap_or_default();
            // type 0 = subtitle; the first (best) one is shown
            // SAFETY: live player, valid C string (copied by libVLC)
            let rc = unsafe { (self.f.mp_add_slave)(mp, 0, uri.as_ptr(), *show) };
            if rc != 0 {
                log::debug!("subtitle {} not attached yet ({rc})", sub.display());
            }
            rc != 0
        });
    }
    /// Subtitle files of the current media that are not attached yet.
    pub fn subs_pending(&self) -> bool {
        !self.pending_subs.lock().is_empty()
    }
    /// Largest frame of the NEXT video, in pixels: the screen (capped by the
    /// GPU's texture limit) or the light-mode size. libVLC scales down to it
    /// while converting, never up.
    pub fn set_max_size(&self, w: u32, h: u32) {
        self.video.max_w.store(w.max(64), Ordering::Relaxed);
        self.video.max_h.store(h.max(64), Ordering::Relaxed);
    }
    /// (displayed, lost) pictures of the current media, from libVLC's stats.
    pub fn frame_stats(&self) -> Option<(i64, i64)> {
        if self.media.is_null() {
            return None;
        }
        let mut st = Stats::default();
        // SAFETY: live media, valid out-pointer of libVLC 3's stats layout
        (unsafe { (self.f.media_get_stats)(self.media, &mut st) } != 0)
            .then_some((st.displayed_pictures as i64, st.lost_pictures as i64))
    }
    pub fn audio_tracks(&self) -> Vec<Track> {
        // SAFETY: live player; the list is released by tracks()
        self.tracks(unsafe { (self.f.audio_tracks)(self.mp()) })
    }
    pub fn audio_track(&self) -> i32 {
        // SAFETY: live player
        unsafe { (self.f.audio_get_track)(self.mp()) }
    }
    pub fn set_audio_track(&self, id: i32) {
        // SAFETY: live player
        unsafe { (self.f.audio_set_track)(self.mp(), id) };
    }
    pub fn sub_tracks(&self) -> Vec<Track> {
        // SAFETY: live player; the list is released by tracks()
        self.tracks(unsafe { (self.f.spu_tracks)(self.mp()) })
    }
    pub fn sub_track(&self) -> i32 {
        // SAFETY: live player
        unsafe { (self.f.spu_get)(self.mp()) }
    }
    pub fn set_sub_track(&self, id: i32) {
        // SAFETY: live player
        unsafe { (self.f.spu_set)(self.mp(), id) };
    }
    /// Subtitle delay in ms (+ = later).
    pub fn sub_delay(&self) -> i64 {
        // SAFETY: live player
        (unsafe { (self.f.spu_get_delay)(self.mp()) }) / 1000
    }
    pub fn set_sub_delay(&self, ms: i64) {
        // SAFETY: live player
        unsafe { (self.f.spu_set_delay)(self.mp(), ms * 1000) };
    }
    fn tracks(&self, list: *mut TrackDesc) -> Vec<Track> {
        let mut out = Vec::new();
        let mut p = list;
        while !p.is_null() {
            // SAFETY: a node of libVLC's list, valid until it is released below
            let d = unsafe { &*p };
            let name = if d.name.is_null() {
                format!("#{}", d.id)
            } else {
                // SAFETY: non-null, NUL-terminated
                unsafe { CStr::from_ptr(d.name) }
                    .to_string_lossy()
                    .into_owned()
            };
            out.push(Track { id: d.id, name });
            p = d.next;
        }
        if !list.is_null() {
            // SAFETY: the list head libVLC returned, released once
            unsafe { (self.f.track_list_release)(list) };
        }
        out
    }
    /// The video's own size in pixels, (0, 0) until its output exists.
    /// Frames may arrive at another size (vmem reports the decoder's padded
    /// height, e.g. 640x386 for 640x360): draw them with THIS aspect.
    pub fn source_size(&self) -> (u32, u32) {
        let (mut w, mut h) = (0, 0);
        // SAFETY: live player, valid out-pointers
        if unsafe { (self.f.video_get_size)(self.mp(), 0, &mut w, &mut h) } == 0 && w > 0 && h > 0 {
            return (w, h);
        }
        let d = *self.video.dims.lock();
        (d.3, d.4)
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.stop_player();
        // SAFETY: stop joined libVLC's threads, so no callback runs after
        // it; then players and instance are released exactly once.
        unsafe {
            if !self.media.is_null() {
                (self.f.media_release)(self.media);
            }
            if !self.mp_native.is_null() {
                (self.f.mp_release)(self.mp_native);
            }
            (self.f.mp_release)(self.mp_memory);
            (self.f.release)(self.inst);
        }
    }
}

/// Handle messages other threads SEND to this thread's windows (only those:
/// posted input stays queued for the UI), see `Engine::stop_player`.
fn answer_sent_messages() {
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            MSG, PM_NOREMOVE, PM_QS_SENDMESSAGE, PeekMessageW,
        };
        // SAFETY: PeekMessage delivers pending sent messages as a side effect
        unsafe {
            let mut msg: MSG = std::mem::zeroed();
            PeekMessageW(
                &mut msg,
                std::ptr::null_mut(),
                0,
                0,
                PM_NOREMOVE | PM_QS_SENDMESSAGE,
            );
        }
    }
}

fn errmsg(f: &Fns) -> String {
    // SAFETY: libvlc_errmsg returns NULL or a thread-local C string
    let p = unsafe { (f.errmsg)() };
    if p.is_null() {
        "unknown error".into()
    } else {
        // SAFETY: non-null, NUL-terminated
        unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned()
    }
}

/// The frame size for a `sw` x `sh` video that must fit `max_w` x `max_h`:
/// aspect kept, never upscaled, width a multiple of 8 (rows then need no
/// padding: one memcpy per frame) and height even.
pub fn frame_size(sw: u32, sh: u32, max_w: u32, max_h: u32) -> (u32, u32) {
    let scale = (max_w as f64 / sw.max(1) as f64)
        .min(max_h as f64 / sh.max(1) as f64)
        .min(1.0);
    // + a hair: 2160 * (768 / 2160) must give 768, not 767.99
    let px = |side: u32| (side as f64 * scale + 1e-6) as u32;
    ((px(sw) & !7).max(8), (px(sh) & !1).max(2))
}

/// libVLC asks which format to deliver: RGBA that fits the screen.
unsafe extern "C" fn cb_format(
    opaque: *mut *mut c_void,
    chroma: *mut c_char,
    width: *mut c_uint,
    height: *mut c_uint,
    pitches: *mut c_uint,
    lines: *mut c_uint,
) -> c_uint {
    // SAFETY: libVLC passes valid pointers; *opaque is the Video set in new()
    unsafe {
        let video = &*(*opaque as *const Video);
        let (sw, sh) = (*width, *height);
        let (w, h) = frame_size(
            sw,
            sh,
            video.max_w.load(Ordering::Relaxed),
            video.max_h.load(Ordering::Relaxed),
        );
        log::info!("video {sw}x{sh} delivered as RGBA {w}x{h}");
        std::ptr::copy_nonoverlapping(c"RGBA".as_ptr(), chroma, 4);
        *width = w;
        *height = h;
        let pitch = w * 4; // 32-byte aligned: w is a multiple of 8
        *pitches = pitch;
        *lines = (h + 31) & !31;
        // buffer and dims change together under the buffer lock, so
        // cb_display never pairs new dims with the old buffer
        video.raw.lock();
        *video.buf.get() = vec![0u32; (pitch as usize / 4) * (*lines as usize) + 16];
        *video.dims.lock() = (w, h, pitch, sw, sh);
        video.raw.unlock();
    }
    1
}

unsafe extern "C" fn cb_cleanup(_opaque: *mut c_void) {}

unsafe extern "C" fn cb_lock(opaque: *mut c_void, planes: *mut *mut c_void) -> *mut c_void {
    // SAFETY: opaque is the Video; the buffer stays locked until cb_unlock
    unsafe {
        let video = &*(opaque as *const Video);
        video.raw.lock();
        *planes = (*video.buf.get()).as_mut_ptr() as *mut c_void;
        let now = video.now_ns();
        video.counters.locked_at_ns.store(now, Ordering::Relaxed);
    }
    std::ptr::null_mut()
}

unsafe extern "C" fn cb_unlock(
    opaque: *mut c_void,
    _pic: *mut c_void,
    _planes: *const *mut c_void,
) {
    // SAFETY: opaque is the Video; paired with the lock taken in cb_lock
    let video = unsafe { &*(opaque as *const Video) };
    let c = &video.counters;
    let took = video.now_ns() - c.locked_at_ns.load(Ordering::Relaxed);
    c.convert_ns.fetch_add(took, Ordering::Relaxed);
    c.convert_max_ns.fetch_max(took, Ordering::Relaxed);
    c.converted.fetch_add(1, Ordering::Relaxed);
    // SAFETY: paired with the lock taken in cb_lock
    unsafe { video.raw.unlock() }
}

unsafe extern "C" fn cb_display(opaque: *mut c_void, _pic: *mut c_void) {
    // SAFETY: opaque is the Video; buf and dims are read under its lock
    let video = unsafe { &*(opaque as *const Video) };
    let start = video.now_ns();
    video.raw.lock();
    let (w, h, pitch, ..) = *video.dims.lock();
    let (w, h, pitch) = (w as usize, h as usize, pitch as usize);
    // SAFETY: we hold the buffer lock
    let buf = unsafe { &*video.buf.get() };
    // SAFETY: u32 -> u8 view of the same initialised memory
    let bytes = unsafe { std::slice::from_raw_parts(buf.as_ptr() as *const u8, buf.len() * 4) };
    // never panic here (a panic cannot unwind out of a C callback)
    let fits = w > 0 && h > 0 && pitch == w * 4 && bytes.len() >= w * h * 4;
    let mut pixels = Vec::new();
    if fits {
        // zeroed = calloc: fresh pages, no fill pass before the copy
        pixels = vec![Color32::TRANSPARENT; w * h];
        // SAFETY: Color32 is repr(C) [u8; 4]: a byte view of the new buffer
        let rgba =
            unsafe { std::slice::from_raw_parts_mut(pixels.as_mut_ptr().cast::<u8>(), w * h * 4) };
        rgba.copy_from_slice(&bytes[..w * h * 4]); // rows are unpadded: one memcpy
        opaque_alpha(rgba, w);
    }
    // SAFETY: paired with the lock above
    unsafe { video.raw.unlock() };
    if !fits {
        return;
    }
    *video.latest.lock() = Some(Frame {
        width: w,
        height: h,
        pixels,
    });
    let c = &video.counters;
    c.copy_ns
        .fetch_add(video.now_ns() - start, Ordering::Relaxed);
    c.frames.fetch_add(1, Ordering::Relaxed);
    (video.on_frame)();
}

/// Make every pixel opaque, but only when libVLC's converter left another
/// alpha (swscale writes 255; the first row tells): skips a pass over the
/// whole frame in the usual case.
fn opaque_alpha(rgba: &mut [u8], width: usize) {
    if rgba[..width * 4]
        .as_chunks::<4>()
        .0
        .iter()
        .all(|p| p[3] == 255)
    {
        return;
    }
    for px in rgba.as_chunks_mut::<4>().0 {
        px[3] = 255;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_bytes_are_rgba() {
        let f = Frame {
            width: 2,
            height: 1,
            pixels: vec![
                Color32::from_rgb(1, 2, 3),
                Color32::from_rgba_premultiplied(4, 5, 6, 255),
            ],
        };
        assert_eq!(f.rgba(), [1, 2, 3, 255, 4, 5, 6, 255]);
    }

    #[test]
    fn frames_fit_the_screen() {
        // 1080p film on a 1366x768 laptop: one pass to screen size
        assert_eq!(frame_size(1920, 1080, 1366, 768), (1360, 768));
        // 4K on a 1080p screen
        assert_eq!(frame_size(3840, 2160, 1920, 1080), (1920, 1080));
        // never upscaled; width rounded down to a multiple of 8
        assert_eq!(frame_size(640, 360, 1920, 1080), (640, 360));
        assert_eq!(frame_size(854, 480, 1920, 1080), (848, 480));
        // portrait on a landscape screen: the height decides
        assert_eq!(frame_size(1080, 1920, 1366, 768), (432, 768));
        // light mode: longest side 1280
        assert_eq!(frame_size(3840, 2160, 1280, 1280), (1280, 720));
        assert_eq!(frame_size(3840, 2160, 1366, 768), (1360, 768));
    }

    #[test]
    fn alpha_fixed_only_when_needed() {
        let mut ok = vec![9, 9, 9, 255, 8, 8, 8, 255];
        opaque_alpha(&mut ok, 2);
        assert_eq!(ok, [9, 9, 9, 255, 8, 8, 8, 255]);
        let mut zero = vec![9, 9, 9, 0, 8, 8, 8, 0];
        opaque_alpha(&mut zero, 2);
        assert_eq!(zero, [9, 9, 9, 255, 8, 8, 8, 255]);
    }
}

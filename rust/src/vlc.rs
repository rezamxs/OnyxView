//! Video and audio through libVLC 3, loaded at run time from the app folder
//! (`libvlc.dll` + `libvlccore.dll` + `plugins\`), so a missing or broken
//! libVLC only disables video/audio instead of stopping the app.
//!
//! Frames come back through libVLC's memory callbacks ("vmem") as RV32 and
//! are handed to the UI as RGBA; egui scales them on the GPU. The Python app
//! embedded libVLC's own child window instead, which swallowed mouse input
//! and needed cursor polling — drawing the frame ourselves removes that.

use std::ffi::{CStr, CString, c_char, c_int, c_uint, c_void};
use std::path::Path;
use std::sync::Arc;

use libloading::Library;
use parking_lot::Mutex;
use parking_lot::lock_api::RawMutex as _;

/// Frames wider or taller than this are scaled down by libVLC before they
/// reach us: a 4K frame would be 33 MB per upload. The GPU scales the rest.
const MAX_FRAME_SIDE: u32 = 1920;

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
}

/// The latest decoded frame, RGBA, for the UI thread.
#[derive(Default)]
pub struct Frame {
    pub width: usize,
    pub height: usize,
    pub rgba: Vec<u8>,
}

/// Shared between the libVLC video threads and the UI.
struct Video {
    /// Guards `buf` from libVLC's lock() to unlock() and while display() reads it.
    raw: parking_lot::RawMutex,
    buf: std::cell::UnsafeCell<Vec<u32>>,
    /// (frame width, height, pitch in bytes, source width, source height)
    dims: Mutex<(u32, u32, u32, u32, u32)>,
    latest: Mutex<Option<Frame>>,
    on_frame: Box<dyn Fn() + Send + Sync>,
}

// SAFETY: `buf` is only touched between raw.lock() and raw.unlock().
unsafe impl Sync for Video {}

pub struct Engine {
    f: Fns,
    inst: Inst,
    mp: Inst,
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

impl Engine {
    /// Load libVLC and create one reusable media player. `on_frame` is called
    /// from a libVLC thread whenever a new frame is ready (request a repaint).
    pub fn new(on_frame: impl Fn() + Send + Sync + 'static) -> Result<Self, String> {
        let path = lib_path();
        if cfg!(windows)
            && let Some(dir) = path.parent()
        {
            // SAFETY: set once at start-up before libVLC (or any other thread) reads it
            unsafe { std::env::set_var("VLC_PLUGIN_PATH", dir.join("plugins")) };
        }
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
        };
        // The lean option set first; the bare one if this build rejects an option.
        // ONYXVIEW_VLC_ARGS adds options for diagnostics (CI: --aout=adummy, no sound card).
        let extra = std::env::var("ONYXVIEW_VLC_ARGS").unwrap_or_default();
        let mut inst = std::ptr::null_mut();
        for opts in [
            &[
                "--no-video-title-show",
                "--no-stats",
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
        let mp = unsafe { (f.mp_new)(inst) };
        if mp.is_null() {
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
            on_frame: Box::new(on_frame),
        });
        let opaque = Arc::as_ptr(&video) as *mut c_void;
        // SAFETY: the callbacks only use `opaque`, which `video` keeps alive
        // until Drop has stopped and released the player.
        unsafe {
            (f.video_set_callbacks)(mp, Some(cb_lock), Some(cb_unlock), Some(cb_display), opaque);
            (f.video_set_format_callbacks)(mp, Some(cb_format), Some(cb_cleanup));
        }
        Ok(Self {
            f,
            inst,
            mp,
            video,
            _lib: lib,
        })
    }

    /// Start playing `path` (replaces the current media).
    pub fn play(&mut self, path: &Path) -> Result<(), String> {
        self.stop();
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
        // SAFETY: the player keeps its own reference to media
        unsafe {
            (self.f.mp_set_media)(self.mp, media);
            (self.f.media_release)(media);
        }
        // SAFETY: live player
        if unsafe { (self.f.mp_play)(self.mp) } != 0 {
            return Err(format!(
                "libVLC could not play the file: {}",
                errmsg(&self.f)
            ));
        }
        Ok(())
    }

    /// Stop and drop the media (blocks until libVLC's threads have stopped).
    pub fn stop(&mut self) {
        // SAFETY: live player; a null media detaches the current one
        unsafe {
            (self.f.mp_stop)(self.mp);
            (self.f.mp_set_media)(self.mp, std::ptr::null_mut());
        }
        *self.video.latest.lock() = None;
        *self.video.dims.lock() = (0, 0, 0, 0, 0);
    }

    pub fn state(&self) -> State {
        // SAFETY: live player
        match unsafe { (self.f.mp_get_state)(self.mp) } {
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
        unsafe { (self.f.mp_set_pause)(self.mp, pause as c_int) }
    }
    /// Position in ms (0 when unknown).
    pub fn time(&self) -> i64 {
        // SAFETY: live player
        unsafe { (self.f.mp_get_time)(self.mp) }.max(0)
    }
    pub fn set_time(&self, ms: i64) {
        // SAFETY: live player
        unsafe { (self.f.mp_set_time)(self.mp, ms.max(0)) }
    }
    /// Duration in ms (0 when unknown).
    pub fn length(&self) -> i64 {
        // SAFETY: live player
        unsafe { (self.f.mp_get_length)(self.mp) }.max(0)
    }
    pub fn set_rate(&self, rate: f32) {
        // SAFETY: live player
        unsafe { (self.f.mp_set_rate)(self.mp, rate) };
    }
    /// 0..=100
    pub fn set_volume(&self, v: i32) {
        // SAFETY: live player
        unsafe { (self.f.audio_set_volume)(self.mp, v.clamp(0, 100)) };
    }
    pub fn set_mute(&self, mute: bool) {
        // SAFETY: live player
        unsafe { (self.f.audio_set_mute)(self.mp, mute as c_int) }
    }
    /// The newest frame since the last call, if any.
    pub fn take_frame(&self) -> Option<Frame> {
        self.video.latest.lock().take()
    }
    /// The video's own size in pixels, (0, 0) until its output exists.
    /// Frames may arrive at another size (vmem reports the decoder's padded
    /// height, e.g. 640x386 for 640x360): draw them with THIS aspect.
    pub fn source_size(&self) -> (u32, u32) {
        let (mut w, mut h) = (0, 0);
        // SAFETY: live player, valid out-pointers
        if unsafe { (self.f.video_get_size)(self.mp, 0, &mut w, &mut h) } == 0 && w > 0 && h > 0 {
            return (w, h);
        }
        let d = *self.video.dims.lock();
        (d.3, d.4)
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        // SAFETY: stop() joins libVLC's threads, so no callback runs after
        // it; then player and instance are released exactly once.
        unsafe {
            (self.f.mp_stop)(self.mp);
            (self.f.mp_release)(self.mp);
            (self.f.release)(self.inst);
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

/// libVLC asks which format to deliver: RV32 at most MAX_FRAME_SIDE a side.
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
        let scale = (MAX_FRAME_SIDE as f64 / sw.max(sh).max(1) as f64).min(1.0);
        let (w, h) = (
            ((sw as f64 * scale) as u32).max(2) & !1,
            ((sh as f64 * scale) as u32).max(2) & !1,
        );
        std::ptr::copy_nonoverlapping(c"RV32".as_ptr(), chroma, 4);
        *width = w;
        *height = h;
        let pitch = (w * 4 + 31) & !31;
        *pitches = pitch;
        *lines = (h + 31) & !31;
        video.raw.lock();
        *video.buf.get() = vec![0u32; (pitch as usize / 4) * (*lines as usize) + 16];
        video.raw.unlock();
        *video.dims.lock() = (w, h, pitch, sw, sh);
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
    }
    std::ptr::null_mut()
}

unsafe extern "C" fn cb_unlock(
    opaque: *mut c_void,
    _pic: *mut c_void,
    _planes: *const *mut c_void,
) {
    // SAFETY: paired with the lock taken in cb_lock
    unsafe { (*(opaque as *const Video)).raw.unlock() }
}

unsafe extern "C" fn cb_display(opaque: *mut c_void, _pic: *mut c_void) {
    // SAFETY: opaque is the Video; buf is read under its lock
    let video = unsafe { &*(opaque as *const Video) };
    let (w, h, pitch, ..) = *video.dims.lock();
    if w == 0 || h == 0 {
        return;
    }
    let mut rgba = vec![0u8; w as usize * h as usize * 4];
    video.raw.lock();
    // SAFETY: we hold the buffer lock
    let buf = unsafe { &*video.buf.get() };
    // SAFETY: u32 -> u8 view of the same initialised memory
    let bytes = unsafe { std::slice::from_raw_parts(buf.as_ptr() as *const u8, buf.len() * 4) };
    for y in 0..h as usize {
        let row = &bytes[y * pitch as usize..][..w as usize * 4];
        let dst_row = &mut rgba[y * w as usize * 4..][..w as usize * 4];
        for (dst, src) in dst_row
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(row.as_chunks::<4>().0)
        {
            *dst = [src[2], src[1], src[0], 255]; // RV32 is B, G, R, X in memory
        }
    }
    // SAFETY: paired with the lock above
    unsafe { video.raw.unlock() };
    *video.latest.lock() = Some(Frame {
        width: w as usize,
        height: h as usize,
        rgba,
    });
    (video.on_frame)();
}

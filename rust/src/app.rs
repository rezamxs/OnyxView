//! The window: one mixed playlist (photos, GIFs, video, audio) with a sidebar,
//! a toolbar and a floating control bar, ported from `onyxview/app.py`.

use std::collections::{HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use eframe::egui::{
    self, Align, Align2, Color32, ColorImage, FontId, Key, Layout, Modifiers, Pos2, Rect, Sense,
    TextureHandle, TextureOptions, Ui, Vec2, ViewportCommand, WidgetText, pos2, vec2,
};

use crate::aspect::{self, Aspect};
use crate::bidi;
use crate::i18n::{Lang, digits, tr};
use crate::logic::{self, AttemptGate, Click, ClickDetector, LaunchBatcher};
use crate::media::{self, Decoded};
use crate::playlist::{self, Kind};
use crate::thumbbook::ThumbBook;
use crate::vlc::{self, Engine};

pub const SPEED_STEPS: [f32; 9] = [0.25, 0.5, 0.75, 1.0, 1.25, 1.5, 2.0, 3.0, 4.0];
const THUMB_PX: u32 = 48;
const IDLE_HIDE_S: f64 = 3.0;
const FAIL_ADVANCE_S: f64 = 0.7;
const TOAST_S: f64 = 3.5;
const OPEN_DEBOUNCE_S: f64 = 0.2;
const ACCENT: Color32 = Color32::from_rgb(56, 189, 248);

/// What the user chose and expects back next time (eframe storage).
#[derive(Clone, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Prefs {
    pub lang: Lang,
    pub volume: i32,
    pub muted: bool,
    pub looping: bool,
    pub auto_hide: bool,
    pub show_bar: bool,
    pub video_fill: bool,
    pub aspect_remember: bool,
    pub aspect: Aspect,
    pub custom_ratio: String,
    pub show_sidebar: bool,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            lang: Lang::En,
            volume: 85,
            muted: false,
            looping: false,
            auto_hide: true,
            show_bar: true,
            video_fill: true,
            aspect_remember: false,
            aspect: Aspect::default(),
            custom_ratio: String::new(),
            show_sidebar: true,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Fit {
    Window,
    Width,
    Actual,
}

enum View {
    Welcome,
    Loading,
    Image {
        tex: TextureHandle,
        size: [usize; 2],
    },
    Anim {
        frames: Vec<(TextureHandle, Duration)>,
        size: [usize; 2],
        idx: usize,
        next_at: f64,
        playing: bool,
    },
    Media {
        kind: Kind,
    },
    Error(String),
}

/// Decodes images on a worker thread; results carry the attempt number so a
/// late result for a file the user already left is dropped.
struct Loader {
    tx: Sender<(u64, PathBuf, bool, u32)>,
    rx: Receiver<(u64, Result<Decoded, String>)>,
}

impl Loader {
    fn new(ctx: egui::Context) -> Self {
        let (tx, jobs) = channel::<(u64, PathBuf, bool, u32)>();
        let (done, rx) = channel();
        std::thread::Builder::new()
            .name("image-loader".into())
            .spawn(move || {
                while let Ok(mut job) = jobs.recv() {
                    while let Ok(newer) = jobs.try_recv() {
                        job = newer; // only the newest request matters
                    }
                    let (seq, path, animated, max_side) = job;
                    let r = std::panic::catch_unwind(|| media::decode(&path, animated, max_side))
                        .unwrap_or_else(|_| Err("the decoder crashed on this file".into()));
                    if done.send((seq, r)).is_err() {
                        return;
                    }
                    ctx.request_repaint();
                }
            })
            .ok();
        Self { tx, rx }
    }
}

/// Two background threads making sidebar thumbnails, newest request first.
struct Thumbs {
    queue: Arc<(Mutex<VecDeque<String>>, Condvar)>,
    rx: Receiver<(String, Result<image::RgbaImage, String>)>,
}

impl Thumbs {
    fn new(ctx: egui::Context) -> Self {
        let queue: Arc<(Mutex<VecDeque<String>>, Condvar)> = Arc::default();
        let (tx, rx) = channel();
        for i in 0..2 {
            let (q, tx, ctx) = (queue.clone(), tx.clone(), ctx.clone());
            std::thread::Builder::new()
                .name(format!("thumbs-{i}"))
                .spawn(move || {
                    loop {
                        let path = {
                            let (lock, cv) = &*q;
                            let mut g = lock.lock().unwrap_or_else(|e| e.into_inner());
                            loop {
                                if let Some(p) = g.pop_front() {
                                    break p;
                                }
                                g = cv.wait(g).unwrap_or_else(|e| e.into_inner());
                            }
                        };
                        let r = std::panic::catch_unwind(|| {
                            media::thumbnail(Path::new(&path), THUMB_PX)
                        })
                        .unwrap_or_else(|_| Err("thumbnail decoder crashed".into()));
                        if tx.send((path, r)).is_err() {
                            return;
                        }
                        ctx.request_repaint();
                    }
                })
                .ok();
        }
        Self { queue, rx }
    }
    fn push(&self, paths: Vec<String>) {
        if paths.is_empty() {
            return;
        }
        let (lock, cv) = &*self.queue;
        lock.lock().unwrap_or_else(|e| e.into_inner()).extend(paths);
        cv.notify_all();
    }
    /// Drop work that has not started (rows scrolled away / list rebuilt).
    fn clear(&self) {
        self.queue
            .0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
    }
}

struct Icons(std::collections::HashMap<&'static str, TextureHandle>);

macro_rules! icon_files {
    ($($name:literal),*) => { &[$(($name, include_bytes!(concat!("../../onyxview/icons/", $name, ".svg")))),*] };
}
const ICONS: &[(&str, &[u8])] = icon_files!(
    "play",
    "pause",
    "skip-back",
    "skip-forward",
    "volume-2",
    "volume-x",
    "repeat",
    "crop",
    "maximize",
    "minimize",
    "x",
    "image",
    "image-play",
    "clapperboard",
    "music",
    "list"
);

impl Icons {
    fn load(ctx: &egui::Context) -> Self {
        let mut map = std::collections::HashMap::new();
        for (name, svg) in ICONS {
            let Ok(tree) = resvg::usvg::Tree::from_data(svg, &Default::default()) else {
                continue;
            };
            let Some(mut pm) = resvg::tiny_skia::Pixmap::new(48, 48) else {
                continue;
            };
            resvg::render(
                &tree,
                resvg::tiny_skia::Transform::from_scale(2.0, 2.0),
                &mut pm.as_mut(),
            );
            let img = ColorImage::from_rgba_premultiplied([48, 48], pm.data());
            map.insert(
                *name,
                ctx.load_texture(format!("icon-{name}"), img, TextureOptions::LINEAR),
            );
        }
        Self(map)
    }
    fn image(&self, name: &str, px: f32) -> Option<egui::Image<'static>> {
        self.0
            .get(name)
            .map(|t| egui::Image::from_texture((t.id(), vec2(px, px))))
    }
}

pub struct SmokeTest {
    pub report: PathBuf,
    pub after_s: f64,
    pub renderer: &'static str,
}

pub struct OnyxApp {
    prefs: Prefs,
    playlist: Vec<PathBuf>,
    index: Option<usize>,
    failed: HashSet<usize>,
    attempts: AttemptGate,
    advance_at: Option<(f64, u64)>,
    view: View,
    // photo view
    zoom: f32,
    fit: Fit,
    rotation: u32,
    pan: Vec2,
    tall: bool,
    sized_index: Option<usize>,
    // video / audio
    engine: Option<Result<Engine, String>>,
    media_active: bool,
    /// a frame was shown or time advanced since this file started
    media_progress: bool,
    video_tex: Option<TextureHandle>,
    video_size: [usize; 2],
    /// the picture's real shape (frames can come padded, see Engine::source_size)
    video_aspect: (u32, u32),
    speed_idx: usize,
    seek_drag: Option<f32>,
    // workers
    loader: Loader,
    thumbs: Thumbs,
    book: ThumbBook<TextureHandle>,
    ipc_rx: Receiver<Vec<String>>,
    batcher: LaunchBatcher,
    pending_open: Option<(f64, Vec<String>)>,
    // chrome
    icons: Icons,
    toast: Option<(String, f64)>,
    last_activity: f64,
    controls_hidden: bool,
    fullscreen: bool,
    auto_fs: bool,
    info_chip: bool,
    clicks: ClickDetector,
    sidebar_focus: bool,
    sidebar_sel: usize,
    scroll_to_current: bool,
    format_window: bool,
    custom_mode: Option<&'static str>,
    custom_text: String,
    max_tex: u32,
    smoke: Option<SmokeTest>,
    ctx: egui::Context,
}

impl OnyxApp {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        initial: Vec<String>,
        ipc_rx: Receiver<Vec<String>>,
        smoke: Option<SmokeTest>,
    ) -> Self {
        let ctx = cc.egui_ctx.clone();
        install_fonts(&ctx);
        ctx.set_visuals(egui::Visuals::dark());
        ctx.all_styles_mut(|s| {
            s.visuals.panel_fill = Color32::from_rgb(14, 14, 18);
            s.visuals.window_fill = Color32::from_rgb(24, 24, 30);
            s.visuals.selection.bg_fill = ACCENT.gamma_multiply(0.45);
        });
        ctx.send_viewport_cmd(ViewportCommand::SetTheme(egui::SystemTheme::Dark));
        let prefs: Prefs = cc
            .storage
            .and_then(|s| eframe::get_value(s, "prefs"))
            .unwrap_or_default();
        let now = ctx.input(|i| i.time);
        let mut batcher = LaunchBatcher::new(1.5);
        batcher.start(&initial, now);
        let mut app = Self {
            prefs,
            playlist: Vec::new(),
            index: None,
            failed: HashSet::new(),
            attempts: AttemptGate::default(),
            advance_at: None,
            view: View::Welcome,
            zoom: 1.0,
            fit: Fit::Window,
            rotation: 0,
            pan: Vec2::ZERO,
            tall: false,
            sized_index: None,
            engine: None,
            media_active: false,
            media_progress: false,
            video_tex: None,
            video_size: [0, 0],
            video_aspect: (0, 0),
            speed_idx: 3,
            seek_drag: None,
            loader: Loader::new(ctx.clone()),
            thumbs: Thumbs::new(ctx.clone()),
            book: ThumbBook::new(600),
            ipc_rx,
            batcher,
            pending_open: None,
            icons: Icons::load(&ctx),
            toast: None,
            last_activity: now,
            controls_hidden: false,
            fullscreen: false,
            auto_fs: false,
            info_chip: false,
            clicks: ClickDetector::new(0.5),
            sidebar_focus: false,
            sidebar_sel: 0,
            scroll_to_current: false,
            format_window: false,
            custom_mode: None,
            custom_text: String::new(),
            max_tex: 8192,
            smoke,
            ctx: ctx.clone(),
        };
        if !app.prefs.aspect_remember {
            app.prefs.aspect = Aspect::default();
        }
        if !initial.is_empty() {
            app.open_paths(&initial);
        }
        app
    }

    fn t(&self, key: &'static str) -> &'static str {
        tr(self.prefs.lang, key)
    }

    /// Text that may be Persian: laid out in visual order.
    fn text(&self, s: &str, size: f32, color: Color32) -> WidgetText {
        bidi::job(s, FontId::proportional(size), color).into()
    }

    fn kind(&self) -> Option<Kind> {
        self.index
            .and_then(|i| self.playlist.get(i))
            .map(|p| playlist::classify(p))
    }

    // ------------------------------------------------------------ playlist
    /// Open files/folders as a NEW playlist (Open with, Ctrl+O, folder button).
    fn open_paths(&mut self, paths: &[String]) {
        let paths: Vec<PathBuf> = paths.iter().map(PathBuf::from).collect();
        let skipped = playlist::count_unsupported(&paths);
        let list = playlist::build_playlist(&paths);
        if list.is_empty() {
            self.toast(self.t("noMedia").to_string());
            return;
        }
        let start = playlist::start_index(&paths, &list);
        self.playlist = list;
        self.index = None;
        self.failed.clear();
        self.rebuild_list();
        if skipped > 0 {
            self.toast(
                self.t("skipped")
                    .replace("{n}", &digits(self.prefs.lang, &skipped.to_string())),
            );
        }
        self.play_index(start);
    }

    /// Drag and drop: append to the current playlist, without duplicates.
    fn append_paths(&mut self, paths: Vec<PathBuf>) {
        let skipped = playlist::count_unsupported(&paths);
        let key = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
        let mut existing: HashSet<PathBuf> = self.playlist.iter().map(|p| key(p)).collect();
        let fresh: Vec<PathBuf> = playlist::build_playlist(&paths)
            .into_iter()
            .filter(|p| existing.insert(key(p)))
            .collect();
        if fresh.is_empty() {
            return;
        }
        let was_empty = self.playlist.is_empty();
        self.playlist.extend(fresh);
        self.rebuild_list();
        if skipped > 0 {
            self.toast(
                self.t("skipped")
                    .replace("{n}", &digits(self.prefs.lang, &skipped.to_string())),
            );
        }
        if was_empty {
            self.play_index(0);
        }
    }

    fn rebuild_list(&mut self) {
        self.book.reset_rows();
        self.thumbs.clear();
        self.book.forget_queued();
        self.scroll_to_current = true;
    }

    fn play_index(&mut self, idx: usize) {
        let Some(path) = self.playlist.get(idx).cloned() else {
            return;
        };
        self.index = Some(idx);
        self.sidebar_sel = idx;
        self.scroll_to_current = true;
        let seq = self.attempts.begin();
        self.advance_at = None;
        // reset ALL per-file state: a photo must never show the last video's time
        self.zoom = 1.0;
        self.fit = Fit::Window;
        self.rotation = 0;
        self.pan = Vec2::ZERO;
        self.tall = false;
        self.sized_index = None;
        self.auto_fs = false;
        self.clicks.reset();
        self.speed_idx = 3;
        self.seek_drag = None;
        if !self.prefs.aspect_remember {
            self.prefs.aspect = Aspect::default();
        }
        self.stop_media();
        log::debug!("play #{idx}: {}", path.display());
        match playlist::classify(&path) {
            kind @ (Kind::Video | Kind::Audio) => self.play_media(&path, kind),
            kind @ (Kind::Image | Kind::Animated) => {
                self.view = View::Loading;
                let _ = self
                    .loader
                    .tx
                    .send((seq, path, kind == Kind::Animated, self.max_tex));
            }
            Kind::Unsupported => self.file_failed("unsupported"),
        }
    }

    fn engine(&mut self, ctx: &egui::Context) -> Result<&mut Engine, String> {
        if self.engine.is_none() {
            let ctx = ctx.clone();
            let e = Engine::new(move || ctx.request_repaint());
            if let Err(err) = &e {
                log::error!("{err}");
            }
            self.engine = Some(e);
        }
        match self.engine.as_mut() {
            Some(Ok(e)) => Ok(e),
            Some(Err(e)) => Err(e.clone()),
            None => Err("libVLC unavailable".into()),
        }
    }

    fn play_media(&mut self, path: &Path, kind: Kind) {
        let ctx = self.ctx.clone();
        let (vol, muted) = (self.prefs.volume, self.prefs.muted);
        let r = self.engine(&ctx).and_then(|e| {
            e.play(path)?;
            e.set_volume(vol);
            e.set_mute(muted);
            e.set_rate(1.0);
            Ok(())
        });
        match r {
            Ok(()) => {
                self.media_active = true;
                self.media_progress = false;
                self.view = View::Media { kind };
            }
            Err(e) => {
                log::warn!("could not play {}: {e}", path.display());
                self.file_failed(&e);
            }
        }
    }

    fn stop_media(&mut self) {
        if self.media_active
            && let Some(Ok(e)) = self.engine.as_mut()
        {
            e.stop();
        }
        self.media_active = false;
        self.video_size = [0, 0];
    }

    /// A file could not be played: error page, toast, then skip to the next
    /// file that has not failed. Handled once per play attempt.
    fn file_failed(&mut self, why: &str) {
        if !self.attempts.claim_failure() {
            return;
        }
        let Some(idx) = self.index else { return };
        let name = self
            .playlist
            .get(idx)
            .map(|p| playlist_name(p))
            .unwrap_or_default();
        log::warn!("could not play {name}: {why}");
        self.failed.insert(idx);
        self.stop_media();
        self.view = View::Error(name.clone());
        if self.failed.len() >= self.playlist.len() {
            self.toast(self.t("allFailed").to_string());
            self.view = View::Welcome;
            return;
        }
        self.toast(self.t("corrupt").replace("{name}", &name));
        let now = self.ctx.input(|i| i.time);
        self.advance_at = Some((now + FAIL_ADVANCE_S, self.attempts.seq));
    }

    fn media_ended(&mut self) {
        self.stop_media();
        let Some(idx) = self.index else { return };
        if self.prefs.looping {
            self.play_index(idx);
        } else if idx + 1 < self.playlist.len() {
            self.next_file();
        } // loop off at the last file: stay there (manual Next/Prev still wrap)
    }

    fn next_file(&mut self) {
        if !self.playlist.is_empty() {
            let i = self.index.map_or(0, |i| (i + 1) % self.playlist.len());
            self.play_index(i);
        }
    }

    fn prev_file(&mut self) {
        if !self.playlist.is_empty() {
            let n = self.playlist.len();
            let i = self.index.map_or(0, |i| (i + n - 1) % n);
            self.play_index(i);
        }
    }

    fn is_playing(&self) -> bool {
        match &self.view {
            View::Media { .. } => {
                matches!(&self.engine, Some(Ok(e)) if self.media_active && e.state() == vlc::State::Playing)
            }
            View::Anim { playing, .. } => *playing,
            _ => false,
        }
    }

    fn toggle_play(&mut self, now: f64) {
        match &mut self.view {
            View::Media { .. } => {
                if let Some(Ok(e)) = &self.engine {
                    if !self.media_active {
                        return;
                    }
                    let playing = e.state() == vlc::State::Playing;
                    e.set_pause(playing);
                    if playing && self.auto_fs {
                        self.exit_fullscreen();
                    }
                }
            }
            View::Anim {
                playing, next_at, ..
            } => {
                *playing = !*playing;
                *next_at = now;
            }
            // Space on a photo steps to the next file, like a slideshow
            View::Image { .. } => self.next_file(),
            _ => {}
        }
    }

    fn seek_by(&mut self, ms: i64) {
        if let Some(Ok(e)) = &self.engine
            && self.media_active
        {
            e.set_time((e.time() + ms).clamp(0, e.length().max(0)));
        }
    }

    fn set_volume(&mut self, v: i32) {
        self.prefs.volume = v.clamp(0, 100);
        if let Some(Ok(e)) = &self.engine {
            e.set_volume(self.prefs.volume);
        }
    }

    fn toggle_mute(&mut self) {
        self.prefs.muted = !self.prefs.muted;
        if let Some(Ok(e)) = &self.engine {
            e.set_mute(self.prefs.muted);
        }
    }

    fn set_speed(&mut self, idx: usize) {
        self.speed_idx = idx.min(SPEED_STEPS.len() - 1);
        if let Some(Ok(e)) = &self.engine {
            e.set_rate(SPEED_STEPS[self.speed_idx]);
        }
    }

    fn zoom_step(&mut self, factor: f32) {
        if matches!(self.view, View::Image { .. } | View::Anim { .. }) {
            let z = (self.zoom * factor).clamp(0.25, 8.0);
            self.pan *= z / self.zoom; // keep the point at the centre in view
            self.zoom = z;
        }
    }

    fn set_fit(&mut self, fit: Fit) {
        self.fit = fit;
        self.zoom = 1.0;
        self.pan = Vec2::ZERO;
    }

    fn toast(&mut self, msg: String) {
        let now = self.ctx.input(|i| i.time);
        self.toast = Some((msg, now + TOAST_S));
    }

    fn toggle_fullscreen(&mut self, ctx: &egui::Context) {
        if self.fullscreen {
            self.exit_fullscreen();
        } else {
            self.fullscreen = true;
            ctx.send_viewport_cmd(ViewportCommand::Fullscreen(true));
        }
    }

    fn exit_fullscreen(&mut self) {
        self.fullscreen = false;
        self.auto_fs = false; // a manual exit cancels auto-fullscreen until the next file
        self.ctx
            .send_viewport_cmd(ViewportCommand::Fullscreen(false));
    }

    // ------------------------------------------------------------ per-frame work
    fn poll(&mut self, ctx: &egui::Context, now: f64) {
        // forwarded launches (single instance): merge the burst, open once
        while let Ok(paths) = self.ipc_rx.try_recv() {
            if let Some(merged) = self.batcher.add(&paths, now) {
                self.pending_open = Some((now + OPEN_DEBOUNCE_S, merged));
            }
            ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(ViewportCommand::Focus);
        }
        if let Some((at, _)) = &self.pending_open {
            if now >= *at {
                if let Some((_, paths)) = self.pending_open.take() {
                    self.open_paths(&paths);
                }
            } else {
                ctx.request_repaint_after(Duration::from_secs_f64(at - now));
            }
        }
        // decoded images
        while let Ok((seq, result)) = self.loader.rx.try_recv() {
            if !self.attempts.is_current(seq) {
                continue; // the user already moved on
            }
            match result {
                Ok(Decoded::Still(img)) => {
                    let size = [img.width() as usize, img.height() as usize];
                    let tex = ctx.load_texture(
                        "photo",
                        ColorImage::from_rgba_unmultiplied(size, img.as_raw()),
                        TextureOptions::LINEAR,
                    );
                    self.tall = logic::is_tall_or_wide(size[0] as i64, size[1] as i64);
                    if self.tall {
                        self.fit = Fit::Width;
                    }
                    self.view = View::Image { tex, size };
                    self.size_window_to(ctx, size);
                }
                Ok(Decoded::Anim(frames)) => {
                    let size = [frames[0].0.width() as usize, frames[0].0.height() as usize];
                    let frames = frames
                        .into_iter()
                        .enumerate()
                        .map(|(i, (img, d))| {
                            let s = [img.width() as usize, img.height() as usize];
                            (
                                ctx.load_texture(
                                    format!("anim-{i}"),
                                    ColorImage::from_rgba_unmultiplied(s, img.as_raw()),
                                    TextureOptions::LINEAR,
                                ),
                                d,
                            )
                        })
                        .collect();
                    self.view = View::Anim {
                        frames,
                        size,
                        idx: 0,
                        next_at: now,
                        playing: true,
                    };
                    self.size_window_to(ctx, size);
                }
                Err(e) => self.file_failed(&e),
            }
        }
        // GIF frames
        if let View::Anim {
            frames,
            idx,
            next_at,
            playing,
            ..
        } = &mut self.view
            && *playing
        {
            if now >= *next_at {
                *idx = (*idx + 1) % frames.len();
                *next_at = now + frames[*idx].1.as_secs_f64();
            }
            ctx.request_repaint_after(Duration::from_secs_f64((*next_at - now).max(0.005)));
        }
        // thumbnails
        while let Ok((path, r)) = self.thumbs.rx.try_recv() {
            match r {
                Ok(img) => {
                    let s = [img.width() as usize, img.height() as usize];
                    let tex = ctx.load_texture(
                        format!("thumb:{path}"),
                        ColorImage::from_rgba_unmultiplied(s, img.as_raw()),
                        TextureOptions::LINEAR,
                    );
                    self.book.loaded(&path, tex);
                }
                Err(e) => {
                    log::debug!("no thumbnail for {path}: {e}");
                    self.book.load_failed(&path);
                }
            }
        }
        // libVLC: frames, state, end of file, failures
        if self.media_active
            && let Some(Ok(e)) = &self.engine
        {
            if let Some(f) = e.take_frame() {
                let img = ColorImage::from_rgba_premultiplied([f.width, f.height], &f.rgba);
                match &mut self.video_tex {
                    Some(t) => t.set(img, TextureOptions::LINEAR),
                    None => {
                        self.video_tex =
                            Some(ctx.load_texture("video", img, TextureOptions::LINEAR))
                    }
                }
                self.video_size = [f.width, f.height];
            }
            let (state, (sw, sh)) = (e.state(), e.source_size());
            self.media_progress |= self.video_size[0] > 0 || e.time() > 0 || e.length() > 0;
            self.video_aspect = if sw > 0 {
                (sw, sh)
            } else {
                (self.video_size[0] as u32, self.video_size[1] as u32)
            };
            if self.sized_index != self.index && sw > 0 {
                self.size_window_to(ctx, [sw as usize, sh as usize]);
            }
            match state {
                vlc::State::Error => {
                    let why = "libVLC reported an error".to_string();
                    self.file_failed(&why);
                }
                // libVLC "plays" many broken files to an instant end: that is a failure too
                vlc::State::Ended if !self.media_progress => {
                    self.file_failed("nothing in the file could be played")
                }
                vlc::State::Ended => self.media_ended(),
                _ => ctx.request_repaint_after(Duration::from_millis(250)),
            }
        }
        // the pending skip after a failure (unless the user picked something else)
        if let Some((at, seq)) = self.advance_at {
            if now >= at {
                self.advance_at = None;
                if self.attempts.is_current(seq)
                    && let Some(next) = logic::next_unfailed(
                        self.index.map_or(-1, |i| i as i64),
                        self.playlist.len(),
                        &self.failed,
                    )
                {
                    self.play_index(next);
                }
            } else {
                ctx.request_repaint_after(Duration::from_secs_f64(at - now));
            }
        }
        if let Some((_, until)) = &self.toast {
            if now >= *until {
                self.toast = None;
            } else {
                ctx.request_repaint_after(Duration::from_secs_f64(until - now));
            }
        }
    }

    /// Resize the window to the media's native size (capped at 90% of the
    /// screen), once per file, never while maximized or fullscreen.
    fn size_window_to(&mut self, ctx: &egui::Context, size: [usize; 2]) {
        self.sized_index = self.index;
        let (maximized, monitor) = ctx.input(|i| {
            (
                i.viewport().maximized.unwrap_or(false),
                i.viewport().monitor_size,
            )
        });
        if self.fullscreen || maximized || size[0] == 0 {
            return;
        }
        let Some(monitor) = monitor else { return };
        let (w, h) = if self.tall {
            ((size[0] as f32).min(720.0) as i64, (monitor.y * 0.9) as i64)
        } else {
            logic::fit_size(
                size[0] as i64,
                size[1] as i64,
                monitor.x as f64,
                monitor.y as f64 - 80.0,
            )
        };
        let side = if self.prefs.show_sidebar { 240.0 } else { 0.0 };
        // never so small that the toolbar and the control bar stop fitting
        let target = vec2(w as f32 + side, h as f32 + 44.0)
            .max(vec2(760.0, 460.0))
            .min(monitor * 0.95);
        ctx.send_viewport_cmd(ViewportCommand::InnerSize(target));
    }

    // ------------------------------------------------------------ input
    fn shortcuts(&mut self, ctx: &egui::Context, now: f64) {
        if ctx.egui_wants_keyboard_input() {
            return; // typing in the custom-ratio field
        }
        let pressed = |m: Modifiers, k: Key| ctx.input_mut(|i| i.consume_key(m, k));
        let none = Modifiers::NONE;
        let kind = self.kind();
        let photo = matches!(kind, Some(Kind::Image | Kind::Animated));
        if pressed(none, Key::Space) {
            self.toggle_play(now);
        }
        if pressed(none, Key::ArrowLeft) {
            if self.sidebar_focus {
                self.sidebar_sel = self.sidebar_sel.saturating_sub(1);
                self.scroll_to_current = true;
            } else if photo {
                self.prev_file();
            } else {
                self.seek_by(-5000);
            }
        }
        if pressed(none, Key::ArrowRight) {
            if self.sidebar_focus {
                self.sidebar_sel =
                    (self.sidebar_sel + 1).min(self.playlist.len().saturating_sub(1));
                self.scroll_to_current = true;
            } else if photo {
                self.next_file();
            } else {
                self.seek_by(5000);
            }
        }
        if pressed(none, Key::ArrowUp) {
            if self.sidebar_focus {
                self.sidebar_sel = self.sidebar_sel.saturating_sub(1);
                self.scroll_to_current = true;
            } else {
                self.set_volume(self.prefs.volume + 5);
            }
        }
        if pressed(none, Key::ArrowDown) {
            if self.sidebar_focus {
                self.sidebar_sel =
                    (self.sidebar_sel + 1).min(self.playlist.len().saturating_sub(1));
                self.scroll_to_current = true;
            } else {
                self.set_volume(self.prefs.volume - 5);
            }
        }
        if self.sidebar_focus && pressed(none, Key::Enter) {
            self.play_index(self.sidebar_sel);
        }
        if pressed(none, Key::P) {
            self.prev_file();
        }
        if pressed(none, Key::N) {
            self.next_file();
        }
        if pressed(none, Key::M) {
            self.toggle_mute();
        }
        if pressed(none, Key::L) {
            self.prefs.looping = !self.prefs.looping;
        }
        if pressed(none, Key::F) || pressed(none, Key::F11) {
            self.toggle_fullscreen(ctx);
        }
        if self.fullscreen && pressed(none, Key::Escape) {
            self.exit_fullscreen();
        }
        if pressed(Modifiers::COMMAND, Key::O) {
            self.open_files_dialog();
        }
        if pressed(Modifiers::COMMAND, Key::B) {
            self.prefs.show_sidebar = !self.prefs.show_sidebar;
        }
        if pressed(none, Key::Plus)
            || pressed(Modifiers::SHIFT, Key::Equals)
            || pressed(none, Key::Equals)
            || pressed(Modifiers::SHIFT, Key::Plus)
        {
            self.zoom_step(1.25);
        }
        if pressed(none, Key::Minus) {
            self.zoom_step(1.0 / 1.25);
        }
        if pressed(none, Key::Num0) {
            self.set_fit(Fit::Window);
        }
        if pressed(none, Key::I) {
            self.info_chip = !self.info_chip;
        }
        if pressed(none, Key::A) && kind == Some(Kind::Video) {
            self.format_window = !self.format_window;
        }
        let dropped: Vec<PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_path_buf())
                .collect()
        });
        if !dropped.is_empty() {
            self.append_paths(dropped);
        }
    }

    fn open_files_dialog(&mut self) {
        let mut exts: Vec<&str> = Vec::new();
        for list in [
            playlist::VIDEO_EXTS,
            playlist::AUDIO_EXTS,
            playlist::IMAGE_EXTS,
            playlist::ANIMATED_EXTS,
        ] {
            exts.extend_from_slice(list);
        }
        if let Some(files) = rfd::FileDialog::new()
            .set_title(self.t("openFile"))
            .add_filter("Media", &exts)
            .add_filter("All files", &["*"])
            .pick_files()
        {
            let paths: Vec<String> = files
                .iter()
                .map(|p| p.to_string_lossy().into_owned())
                .collect();
            self.open_paths(&paths);
        }
    }

    fn open_folder_dialog(&mut self) {
        if let Some(dir) = rfd::FileDialog::new()
            .set_title(self.t("openFolder"))
            .pick_folder()
        {
            self.open_paths(&[dir.to_string_lossy().into_owned()]);
        }
    }

    // ------------------------------------------------------------ drawing
    fn toolbar(&mut self, ui: &mut Ui, ctx: &egui::Context) {
        let fa = self.prefs.lang == Lang::Fa;
        let layout = if fa {
            Layout::right_to_left(Align::Center)
        } else {
            Layout::left_to_right(Align::Center)
        };
        let c = logic::controls_for_kind(self.kind().map_or("video", Kind::as_str));
        ui.allocate_ui_with_layout(vec2(ui.available_width(), 28.0), layout, |ui| {
            let btn = |ui: &mut Ui, app: &Self, label: &'static str, tip: &'static str| {
                ui.button(app.text(app.t(label), 14.0, Color32::from_gray(228)))
                    .on_hover_text(app.text(app.t(tip), 13.0, Color32::WHITE))
            };
            if fa && btn(ui, self, "tbFiles", "playlist").clicked() {
                self.prefs.show_sidebar = !self.prefs.show_sidebar;
            }
            if !fa {
                if btn(ui, self, "tbOpen", "openFile").clicked() {
                    self.open_files_dialog();
                }
                if btn(ui, self, "tbFolder", "openFolder").clicked() {
                    self.open_folder_dialog();
                }
                ui.separator();
            }
            if c.zoom {
                if btn(ui, self, "tbZoomOut", "zoomOut").clicked() {
                    self.zoom_step(1.0 / 1.25);
                }
                if btn(ui, self, "tbFit", "zoomFit").clicked() {
                    self.set_fit(Fit::Window);
                }
                if btn(ui, self, "tbZoomIn", "zoomIn").clicked() {
                    self.zoom_step(1.25);
                }
                let pct = digits(
                    self.prefs.lang,
                    &format!("{}%", (self.zoom * 100.0).round() as i32),
                );
                ui.label(self.text(&pct, 13.0, Color32::from_gray(200)));
                if btn(ui, self, "tbFitWidth", "fitWidth").clicked() {
                    self.set_fit(Fit::Width);
                }
                if btn(ui, self, "tb1to1", "fit100").clicked() {
                    self.set_fit(Fit::Actual);
                }
            }
            if c.rotate && btn(ui, self, "tbRotate", "rotate").clicked() {
                self.rotation = (self.rotation + 90) % 360;
                self.pan = Vec2::ZERO;
            }
            ui.separator();
            if fa {
                if btn(ui, self, "tbOpen", "openFile").clicked() {
                    self.open_files_dialog();
                }
                if btn(ui, self, "tbFolder", "openFolder").clicked() {
                    self.open_folder_dialog();
                }
            } else if btn(ui, self, "tbFiles", "playlist").clicked() {
                self.prefs.show_sidebar = !self.prefs.show_sidebar;
            }
            ui.separator();
            let bar = ui.selectable_label(
                self.prefs.show_bar,
                self.text(self.t("tbBar"), 14.0, Color32::from_gray(228)),
            );
            if bar
                .on_hover_text(self.text(self.t("bottomBar"), 13.0, Color32::WHITE))
                .clicked()
            {
                self.prefs.show_bar = !self.prefs.show_bar;
            }
            let ah = ui.selectable_label(
                self.prefs.auto_hide,
                self.text(self.t("tbAutoHide"), 14.0, Color32::from_gray(228)),
            );
            if ah
                .on_hover_text(self.text(self.t("autoHide"), 13.0, Color32::WHITE))
                .clicked()
            {
                self.prefs.auto_hide = !self.prefs.auto_hide;
            }
            if ui
                .button(self.text(self.t("language"), 14.0, Color32::from_gray(228)))
                .clicked()
            {
                self.prefs.lang = if fa { Lang::En } else { Lang::Fa };
                self.update_title(ctx);
            }
        });
    }

    fn sidebar(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.label(self.text(self.t("playlist"), 15.0, Color32::WHITE));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let close = self
                    .icons
                    .image("x", 16.0)
                    .map(egui::Button::image)
                    .unwrap_or_else(|| egui::Button::new("x"));
                let r = ui.add(close).on_hover_text(self.text(
                    self.t("hidePlaylist"),
                    13.0,
                    Color32::WHITE,
                ));
                r.widget_info(|| {
                    egui::WidgetInfo::labeled(
                        egui::Role::Button,
                        true,
                        tr(self.prefs.lang, "hidePlaylist"),
                    )
                });
                if r.clicked() {
                    self.prefs.show_sidebar = false;
                }
            });
        });
        ui.separator();
        let row_h = 54.0;
        let n = self.playlist.len();
        let mut scroll = egui::ScrollArea::vertical().auto_shrink(false);
        if self.scroll_to_current {
            self.scroll_to_current = false;
            let target = self.sidebar_sel as f32 * (row_h + ui.spacing().item_spacing.y);
            let view_h = ui.available_height();
            scroll = scroll.vertical_scroll_offset((target - view_h / 2.0).max(0.0));
        }
        let mut clicked = None;
        let mut wanted = Vec::new();
        let resp = scroll.show_rows(ui, row_h, n, |ui, range| {
            // queue thumbnails for visible rows plus a few neighbours
            let lo = range.start.saturating_sub(4);
            let hi = (range.end + 4).min(n);
            for p in &self.playlist[lo..hi] {
                if matches!(playlist::classify(p), Kind::Image | Kind::Animated) {
                    wanted.push(p.to_string_lossy().into_owned());
                }
            }
            for i in range {
                let path = self.playlist[i].clone();
                let key = path.to_string_lossy().into_owned();
                let current = self.index == Some(i);
                let selected = self.sidebar_focus && self.sidebar_sel == i;
                let (rect, r) =
                    ui.allocate_exact_size(vec2(ui.available_width(), row_h), Sense::click());
                let fill = if current {
                    ACCENT.gamma_multiply(0.30)
                } else if selected || r.hovered() {
                    Color32::from_white_alpha(14)
                } else {
                    Color32::TRANSPARENT
                };
                ui.painter().rect_filled(rect, 6.0, fill);
                let thumb_rect = Rect::from_min_size(rect.min + vec2(4.0, 3.0), vec2(48.0, 48.0));
                let kind = playlist::classify(&path);
                if let Some(tex) = self.book.get(&key) {
                    let s = tex.size_vec2();
                    let fit =
                        Rect::from_center_size(thumb_rect.center(), s * (48.0 / s.x.max(s.y)));
                    ui.painter().image(
                        tex.id(),
                        fit,
                        Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                        Color32::WHITE,
                    );
                } else {
                    let icon = match kind {
                        Kind::Video => "clapperboard",
                        Kind::Audio => "music",
                        Kind::Animated => "image-play",
                        _ => "image",
                    };
                    if let Some(img) = self.icons.image(icon, 24.0) {
                        img.paint_at(
                            ui,
                            Rect::from_center_size(thumb_rect.center(), vec2(24.0, 24.0)),
                        );
                    }
                }
                // file names exactly as on disk (never digit-converted)
                let name = playlist_name(&path);
                let galley = ui.painter().layout_job(bidi::job(
                    &name,
                    FontId::proportional(13.0),
                    if current {
                        Color32::WHITE
                    } else {
                        Color32::from_gray(200)
                    },
                ));
                let text_rect =
                    Rect::from_min_max(pos2(thumb_rect.max.x + 8.0, rect.min.y), rect.max);
                ui.painter().with_clip_rect(text_rect).galley(
                    pos2(text_rect.min.x, rect.center().y - galley.size().y / 2.0),
                    galley,
                    Color32::WHITE,
                );
                r.widget_info(|| {
                    egui::WidgetInfo::labeled(egui::Role::ListItem, true, name.clone())
                });
                if r.clicked() {
                    clicked = Some(i);
                }
            }
        });
        let fresh = self.book.to_queue(wanted.iter().map(String::as_str));
        self.thumbs.push(fresh);
        if resp.inner_rect.contains(
            ui.ctx()
                .input(|i| i.pointer.interact_pos().unwrap_or(Pos2::ZERO)),
        ) && ui.ctx().input(|i| i.pointer.any_pressed())
        {
            self.sidebar_focus = true;
        }
        if let Some(i) = clicked {
            self.sidebar_sel = i;
            self.play_index(i);
        }
    }

    fn media_area(&mut self, ui: &mut Ui, ctx: &egui::Context, now: f64) {
        let area = ui.available_rect_before_wrap();
        let resp = ui.allocate_rect(area, Sense::click_and_drag());
        if resp.clicked() || resp.secondary_clicked() || resp.drag_started() {
            self.sidebar_focus = false;
        }
        let painter = ui.painter_at(area);
        let hover = resp.hovered();
        match &self.view {
            View::Welcome => {
                let g = painter.layout_job(bidi::job(
                    self.t("welcome"),
                    FontId::proportional(18.0),
                    Color32::from_gray(170),
                ));
                painter.galley(area.center() - g.size() / 2.0, g, Color32::WHITE);
            }
            View::Loading => {}
            View::Error(name) => {
                let msg = format!("⚠\n{}", self.t("cantPlay").replace("{name}", name));
                let g = painter.layout_job(bidi::job(
                    &msg,
                    FontId::proportional(18.0),
                    Color32::from_rgb(250, 190, 90),
                ));
                painter.galley(area.center() - g.size() / 2.0, g, Color32::WHITE);
            }
            View::Media { kind: Kind::Audio } => {
                let name = self
                    .index
                    .map(|i| playlist_name(&self.playlist[i]))
                    .unwrap_or_default();
                if let Some(img) = self.icons.image("music", 64.0) {
                    img.paint_at(
                        ui,
                        Rect::from_center_size(area.center() - vec2(0.0, 30.0), vec2(64.0, 64.0)),
                    );
                }
                let g = painter.layout_job(bidi::job(
                    &name,
                    FontId::proportional(16.0),
                    Color32::from_gray(220),
                ));
                painter.galley(
                    area.center() + vec2(-g.size().x / 2.0, 20.0),
                    g,
                    Color32::WHITE,
                );
            }
            View::Media { .. } => {
                if let Some(tex) = &self.video_tex
                    && self.video_size[0] > 0
                    && self.video_aspect.0 > 0
                {
                    let (d, uv) = aspect::video_geometry(
                        (area.min.x, area.min.y, area.width(), area.height()),
                        self.video_aspect.0 as f32,
                        self.video_aspect.1 as f32,
                        &self.prefs.aspect,
                        self.prefs.video_fill,
                    );
                    painter.image(
                        tex.id(),
                        Rect::from_min_size(pos2(d.0, d.1), vec2(d.2, d.3)),
                        Rect::from_min_max(pos2(uv.0, uv.1), pos2(uv.2, uv.3)),
                        Color32::WHITE,
                    );
                }
            }
            View::Image { tex, size } => {
                let (id, size) = (tex.id(), *size);
                self.draw_photo(ui, &resp, area, id, size);
            }
            View::Anim {
                frames, size, idx, ..
            } => {
                let (id, size) = (frames[*idx].0.id(), *size);
                self.draw_photo(ui, &resp, area, id, size);
            }
        }
        let kind = self.kind();
        // video: single click = play/pause, double click = fullscreen, wheel = volume
        if kind == Some(Kind::Video) && matches!(self.view, View::Media { .. }) {
            let (down, focused) = ctx.input(|i| (i.pointer.primary_down(), i.focused));
            match self.clicks.feed(now, down, hover, focused) {
                Some(Click::Single) => self.toggle_play(now),
                Some(Click::Double) => self.toggle_fullscreen(ctx),
                None => {}
            }
            if down || resp.clicked() {
                ctx.request_repaint_after(Duration::from_millis(550));
            }
            let wheel = wheel_y(ctx);
            if hover && wheel != 0.0 {
                self.set_volume(self.prefs.volume + if wheel > 0.0 { 5 } else { -5 });
            }
            resp.context_menu(|ui| self.format_menu(ui));
        }
    }

    fn draw_photo(
        &mut self,
        ui: &mut Ui,
        resp: &egui::Response,
        area: Rect,
        tex: egui::TextureId,
        size: [usize; 2],
    ) {
        let rotated = self.rotation % 180 == 90;
        let (iw, ih) = if rotated {
            (size[1] as f32, size[0] as f32)
        } else {
            (size[0] as f32, size[1] as f32)
        };
        let base = match self.fit {
            Fit::Window => (area.width() / iw).min(area.height() / ih),
            Fit::Width => area.width() / iw,
            Fit::Actual => 1.0 / ui.ctx().pixels_per_point(),
        };
        let scale = base * self.zoom;
        let shown = vec2(iw, ih) * scale;
        // wheel: zoom (long photos scroll; Ctrl+wheel always zooms); drag pans
        let (wheel, ctrl) = (wheel_y(ui.ctx()), ui.ctx().input(|i| i.modifiers.ctrl));
        if resp.hovered() && wheel != 0.0 {
            if self.fit == Fit::Width && !ctrl && shown.y > area.height() {
                self.pan.y += wheel;
            } else {
                self.zoom_step(if wheel > 0.0 { 1.25 } else { 1.0 / 1.25 });
            }
        }
        if resp.dragged() {
            self.pan += resp.drag_delta();
        }
        // keep the picture covering the view where it can, centred where it can't
        let limit = ((shown - area.size()) / 2.0).max(Vec2::ZERO);
        let top_align = if self.fit == Fit::Width && shown.y > area.height() {
            limit.y
        } else {
            0.0
        };
        self.pan = self.pan.clamp(-limit, limit);
        if self.fit == Fit::Width && self.zoom == 1.0 && self.pan == Vec2::ZERO && top_align > 0.0 {
            self.pan.y = top_align; // long photos open at the top
        }
        let center = area.center() + self.pan;
        let draw_size = if rotated {
            vec2(shown.y, shown.x)
        } else {
            shown
        };
        let rect = Rect::from_center_size(center, draw_size);
        let img = egui::Image::from_texture((tex, draw_size))
            .rotate((self.rotation as f32).to_radians(), Vec2::splat(0.5));
        let mut clipped = ui.new_child(egui::UiBuilder::new().max_rect(area));
        clipped.set_clip_rect(area);
        img.paint_at(&clipped, rect);
    }

    fn format_menu(&mut self, ui: &mut Ui) {
        let auto = !self.prefs.aspect.active();
        if ui
            .radio(auto, self.text(self.t("ratioAuto"), 14.0, Color32::WHITE))
            .clicked()
        {
            self.prefs.aspect = Aspect::default();
            ui.close();
        }
        for (mode, key) in [
            ("stretch", "ratioStretch"),
            ("crop", "ratioCrop"),
            ("canvas", "ratioCanvas"),
        ] {
            ui.menu_button(self.text(self.t(key), 14.0, Color32::WHITE), |ui| {
                for group in aspect::PRESET_GROUPS {
                    for (label, w, h) in *group {
                        let on = self.prefs.aspect == Aspect::new(mode, *w, *h);
                        if ui.radio(on, *label).clicked() {
                            self.prefs.aspect = Aspect::new(mode, *w, *h);
                            ui.close();
                        }
                    }
                    ui.separator();
                }
                if ui
                    .button(self.text(self.t("ratioCustom"), 14.0, Color32::WHITE))
                    .clicked()
                {
                    self.custom_mode = Some(mode);
                    self.custom_text = self.prefs.custom_ratio.clone();
                    ui.close();
                }
            });
        }
        ui.separator();
        let label = self.text(self.t("ratioRemember"), 14.0, Color32::WHITE);
        ui.checkbox(&mut self.prefs.aspect_remember, label);
        let fill = if self.prefs.video_fill {
            "fitMode"
        } else {
            "fillMode"
        };
        if ui
            .button(self.text(self.t(fill), 14.0, Color32::WHITE))
            .clicked()
        {
            self.prefs.video_fill = !self.prefs.video_fill;
            ui.close();
        }
    }

    fn custom_ratio_dialog(&mut self, ctx: &egui::Context) {
        let Some(mode) = self.custom_mode else { return };
        let mut open = true;
        let mut apply = None;
        egui::Window::new(self.text(self.t("ratioDlgTitle"), 15.0, Color32::WHITE))
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .open(&mut open)
            .show(ctx, |ui| {
                ui.label(self.text(self.t("ratioDlgHint"), 13.0, Color32::from_gray(200)));
                let r = ui.text_edit_singleline(&mut self.custom_text);
                r.request_focus();
                let parsed = aspect::parse_ratio(&self.custom_text);
                if parsed.is_none() && !self.custom_text.trim().is_empty() {
                    ui.label(self.text(
                        self.t("ratioDlgInvalid"),
                        13.0,
                        Color32::from_rgb(250, 120, 120),
                    ));
                }
                ui.horizontal(|ui| {
                    let ok = ui.add_enabled(
                        parsed.is_some(),
                        egui::Button::new(self.text(self.t("ratioApply"), 14.0, Color32::WHITE)),
                    );
                    if ok.clicked() || (parsed.is_some() && ui.input(|i| i.key_pressed(Key::Enter)))
                    {
                        apply = parsed;
                    }
                    if ui
                        .button(self.text(self.t("ratioCancel"), 14.0, Color32::WHITE))
                        .clicked()
                    {
                        self.custom_mode = None;
                    }
                });
            });
        if let Some((w, h)) = apply {
            self.prefs.aspect = Aspect::new(mode, w, h);
            self.prefs.custom_ratio = self.custom_text.clone();
            self.custom_mode = None;
        }
        if !open {
            self.custom_mode = None;
        }
    }

    fn control_bar(&mut self, ui: &mut Ui, ctx: &egui::Context, now: f64) -> Rect {
        let c = logic::controls_for_kind(self.kind().map_or("video", Kind::as_str));
        let lang = self.prefs.lang;
        let area = ui.max_rect();
        let width = (area.width() - 32.0).clamp(200.0, 900.0);
        let r = egui::Area::new(egui::Id::unique("controls"))
            .fixed_pos(pos2(
                area.center().x - width / 2.0,
                area.max.y - if c.seek { 96.0 } else { 64.0 },
            ))
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(Color32::from_rgba_unmultiplied(24, 24, 30, 225))
                    .corner_radius(14.0)
                    .inner_margin(8.0)
                    .show(ui, |ui| {
                        ui.set_width(width - 16.0);
                        if c.seek {
                            ui.horizontal(|ui| {
                                let (pos, len) = match &self.engine {
                                    Some(Ok(e)) if self.media_active => (e.time(), e.length()),
                                    _ => (0, 0),
                                };
                                let hours = len >= 3_600_000;
                                let shown = self.seek_drag.unwrap_or(pos as f32);
                                let time = format!(
                                    "{} / {}",
                                    fmt_time(shown as i64, hours, lang),
                                    if len > 0 {
                                        fmt_time(len, hours, lang)
                                    } else {
                                        tr(lang, "unknownTime").into()
                                    }
                                );
                                let slider_w = (ui.available_width() - 120.0).max(80.0);
                                let mut v = shown;
                                ui.spacing_mut().slider_width = slider_w;
                                let s = ui.add(
                                    egui::Slider::new(&mut v, 0.0..=(len.max(1) as f32))
                                        .show_value(false),
                                );
                                s.widget_info(|| egui::WidgetInfo::slider(true, v as f64, "Seek"));
                                if s.dragged() || s.changed() {
                                    self.seek_drag = Some(v);
                                }
                                if s.drag_stopped() || (s.changed() && !s.dragged()) {
                                    if let Some(Ok(e)) = &self.engine {
                                        e.set_time(v as i64);
                                    }
                                    self.seek_drag = None;
                                }
                                ui.label(bidi::job(
                                    &time,
                                    FontId::monospace(13.0),
                                    Color32::from_gray(220),
                                ));
                            });
                        }
                        ui.horizontal(|ui| {
                            // the pill stays left-to-right in both languages (as in Python)
                            let icon_btn =
                                |ui: &mut Ui, app: &Self, icon: &str, tip: &'static str| {
                                    let b = app
                                        .icons
                                        .image(icon, 20.0)
                                        .map(egui::Button::image)
                                        .unwrap_or_else(|| egui::Button::new(icon.to_string()));
                                    let r = ui.add(b);
                                    let tip_text = tr(lang, tip);
                                    r.widget_info(|| {
                                        egui::WidgetInfo::labeled(
                                            egui::Role::Button,
                                            true,
                                            tip_text,
                                        )
                                    });
                                    r.on_hover_text(app.text(tip_text, 13.0, Color32::WHITE))
                                };
                            if icon_btn(ui, self, "skip-back", "prev").clicked() {
                                self.prev_file();
                            }
                            if c.play {
                                let playing = self.is_playing();
                                if icon_btn(
                                    ui,
                                    self,
                                    if playing { "pause" } else { "play" },
                                    if playing { "pause" } else { "play" },
                                )
                                .clicked()
                                {
                                    self.toggle_play(now);
                                }
                            }
                            if icon_btn(ui, self, "skip-forward", "next").clicked() {
                                self.next_file();
                            }
                            if c.volume {
                                let muted = self.prefs.muted || self.prefs.volume == 0;
                                if icon_btn(
                                    ui,
                                    self,
                                    if muted { "volume-x" } else { "volume-2" },
                                    if self.prefs.muted { "unmute" } else { "mute" },
                                )
                                .clicked()
                                {
                                    self.toggle_mute();
                                }
                                let mut vol = self.prefs.volume;
                                if ui
                                    .scope(|ui| {
                                        ui.spacing_mut().slider_width = 80.0;
                                        ui.add(
                                            egui::Slider::new(&mut vol, 0..=100).show_value(false),
                                        )
                                    })
                                    .inner
                                    .changed()
                                {
                                    self.set_volume(vol);
                                }
                            }
                            if c.speed {
                                let mut idx = self.speed_idx;
                                egui::ComboBox::from_id_salt("speed")
                                    .width(56.0)
                                    .selected_text(self.text(
                                        &digits(lang, &format!("{}×", SPEED_STEPS[idx])),
                                        13.0,
                                        Color32::WHITE,
                                    ))
                                    .show_ui(ui, |ui| {
                                        for (i, s) in SPEED_STEPS.iter().enumerate() {
                                            ui.selectable_value(
                                                &mut idx,
                                                i,
                                                self.text(
                                                    &digits(lang, &format!("{s}×")),
                                                    13.0,
                                                    Color32::WHITE,
                                                ),
                                            );
                                        }
                                    });
                                if idx != self.speed_idx {
                                    self.set_speed(idx);
                                }
                            }
                            if c.looping {
                                let r = icon_btn(ui, self, "repeat", "loop");
                                if self.prefs.looping {
                                    ui.painter().rect_stroke(
                                        r.rect,
                                        4.0,
                                        egui::Stroke::new(1.5, ACCENT),
                                        egui::StrokeKind::Inside,
                                    );
                                }
                                if r.clicked() {
                                    self.prefs.looping = !self.prefs.looping;
                                }
                            }
                            if c.fill == Some(true) {
                                let r = icon_btn(
                                    ui,
                                    self,
                                    "crop",
                                    if self.prefs.video_fill {
                                        "fitMode"
                                    } else {
                                        "fillMode"
                                    },
                                );
                                if self.prefs.video_fill {
                                    ui.painter().rect_stroke(
                                        r.rect,
                                        4.0,
                                        egui::Stroke::new(1.5, ACCENT),
                                        egui::StrokeKind::Inside,
                                    );
                                }
                                if r.clicked() {
                                    self.prefs.video_fill = !self.prefs.video_fill;
                                }
                            }
                            let fs = if self.fullscreen {
                                ("minimize", "exitFullscreen")
                            } else {
                                ("maximize", "fullscreen")
                            };
                            if icon_btn(ui, self, fs.0, fs.1).clicked() {
                                self.toggle_fullscreen(ctx);
                            }
                        });
                    });
            });
        r.response.rect
    }

    fn overlays(&mut self, ctx: &egui::Context, area: Rect) {
        let lang = self.prefs.lang;
        if let Some((msg, _)) = &self.toast {
            let job = bidi::job(msg, FontId::proportional(14.0), Color32::WHITE);
            egui::Area::new(egui::Id::unique("toast"))
                .order(egui::Order::Tooltip)
                .fixed_pos(pos2(area.center().x, area.min.y + 16.0))
                .pivot(Align2::CENTER_TOP)
                .show(ctx, |ui| {
                    egui::Frame::new()
                        .fill(Color32::from_rgba_unmultiplied(20, 20, 26, 235))
                        .corner_radius(10.0)
                        .inner_margin(10.0)
                        .show(ui, |ui| {
                            ui.label(job);
                        });
                });
        }
        if self.info_chip
            && let Some(i) = self.index
        {
            let path = &self.playlist[i];
            let mut parts = vec![format!("{} / {}", i + 1, self.playlist.len())];
            match &self.view {
                View::Image { size, .. } | View::Anim { size, .. } => {
                    parts.push(format!("{}×{}", size[0], size[1]))
                }
                View::Media { kind: Kind::Video } => {
                    if let Some(Ok(e)) = &self.engine {
                        let (w, h) = e.source_size();
                        if w > 0 {
                            parts.push(format!("{w}×{h}"));
                        }
                    }
                    if self.prefs.aspect.active() {
                        parts.push(self.prefs.aspect.label());
                    }
                }
                _ => {}
            }
            if let Ok(m) = std::fs::metadata(path) {
                parts.push(logic::format_bytes(m.len() as i64));
            }
            let text = digits(lang, &parts.join(" · "));
            egui::Area::new(egui::Id::unique("info"))
                .order(egui::Order::Foreground)
                .fixed_pos(area.min + vec2(12.0, 12.0))
                .show(ctx, |ui| {
                    egui::Frame::new()
                        .fill(Color32::from_rgba_unmultiplied(20, 20, 26, 210))
                        .corner_radius(8.0)
                        .inner_margin(6.0)
                        .show(ui, |ui| {
                            ui.label(bidi::job(
                                &text,
                                FontId::proportional(13.0),
                                Color32::from_gray(230),
                            ));
                        });
                });
        }
    }

    fn update_title(&self, ctx: &egui::Context) {
        let app = tr(self.prefs.lang, "appName");
        let title = match self.index.and_then(|i| self.playlist.get(i)) {
            Some(p) => format!("{} — {app}", playlist_name(p)),
            None => app.to_string(),
        };
        ctx.send_viewport_cmd(ViewportCommand::Title(title));
    }

    fn smoke_check(&mut self, ctx: &egui::Context, now: f64) {
        let Some(s) = &self.smoke else { return };
        if now < s.after_s {
            ctx.request_repaint_after(Duration::from_millis(200));
            return;
        }
        let view = match &self.view {
            View::Welcome => "welcome",
            View::Loading => "loading",
            View::Image { .. } => "image",
            View::Anim { .. } => "animated",
            View::Media { kind: Kind::Audio } => "audio",
            View::Media { .. } => "video",
            View::Error(_) => "error",
        };
        let mut failed: Vec<usize> = self.failed.iter().copied().collect();
        failed.sort_unstable();
        let report = serde_json::json!({
            "renderer": s.renderer,
            "playlist": self.playlist.iter().map(|p| playlist_name(p)).collect::<Vec<_>>(),
            "index": self.index,
            "failed": failed,
            "view": view,
            "video_frame": self.video_size,
            "vlc": match &self.engine { Some(Ok(_)) => "ok".to_string(), Some(Err(e)) => e.clone(), None => "not started".into() },
        });
        let _ = std::fs::write(
            &s.report,
            serde_json::to_string_pretty(&report).unwrap_or_default(),
        );
        self.smoke = None;
        ctx.send_viewport_cmd(ViewportCommand::Close);
    }
}

/// Mouse-wheel movement this frame (+ = away from the user).
fn wheel_y(ctx: &egui::Context) -> f32 {
    ctx.input(|i| {
        i.raw
            .events
            .iter()
            .map(|e| {
                if let egui::Event::MouseWheel { delta, .. } = e {
                    delta.y
                } else {
                    0.0
                }
            })
            .sum()
    })
}

fn playlist_name(p: &Path) -> String {
    playlist::display_name(p)
}

/// "1:05" / "1:02:03", Persian digits in fa (`_refresh_time_label`).
pub fn fmt_time(ms: i64, hours: bool, lang: Lang) -> String {
    if ms < 0 {
        return tr(lang, "unknownTime").into();
    }
    let s = ms / 1000;
    let (h, m, sec) = (s / 3600, (s / 60) % 60, s % 60);
    let text = if hours {
        format!("{h}:{m:02}:{sec:02}")
    } else {
        format!("{}:{sec:02}", s / 60)
    };
    digits(lang, &text)
}

fn install_fonts(ctx: &egui::Context) {
    let mut defs = egui::FontDefinitions::default();
    defs.font_data.insert(
        "vazirmatn".into(),
        Arc::new(egui::FontData::from_static(include_bytes!(
            "../assets/Vazirmatn-Regular.ttf"
        ))),
    );
    for fam in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
        defs.families.entry(fam.clone()).or_default().insert(
            if fam == egui::FontFamily::Proportional {
                0
            } else {
                1
            },
            "vazirmatn".into(),
        );
    }
    ctx.set_fonts(defs);
}

impl eframe::App for OnyxApp {
    fn ui(&mut self, ui: &mut Ui, frame: &mut eframe::Frame) {
        let _ = frame;
        let ctx = ui.ctx().clone();
        let now = ctx.input(|i| i.time);
        self.max_tex = ctx.input(|i| i.max_texture_side) as u32;
        let before = (self.index, self.prefs.lang);
        self.shortcuts(&ctx, now);
        self.poll(&ctx, now);

        // activity: any pointer movement or key shows the controls again
        let active = ctx.input(|i| {
            i.pointer.delta() != Vec2::ZERO || !i.events.is_empty() || i.pointer.any_down()
        });
        if active {
            self.last_activity = now;
        }
        let idle = now - self.last_activity >= IDLE_HIDE_S;
        let hide = self.prefs.auto_hide && self.index.is_some() && idle;
        if hide
            && !self.controls_hidden
            && self.kind() == Some(Kind::Video)
            && self.is_playing()
            && !self.fullscreen
        {
            // a running film takes the whole screen while the user watches
            let inside = ctx.input(|i| i.focused && i.pointer.hover_pos().is_some());
            if inside {
                self.auto_fs = true;
                self.fullscreen = true;
                ctx.send_viewport_cmd(ViewportCommand::Fullscreen(true));
            }
        }
        if self.auto_fs
            && self.fullscreen
            && !self.is_playing()
            && matches!(self.view, View::Media { .. })
        {
            self.exit_fullscreen(); // pause / end returns to the window
        }
        self.controls_hidden = hide;
        if self.prefs.auto_hide && self.index.is_some() && !idle {
            ctx.request_repaint_after(Duration::from_secs_f64(
                IDLE_HIDE_S - (now - self.last_activity) + 0.05,
            ));
        }

        let show_toolbar = !self.fullscreen && !self.controls_hidden;
        if show_toolbar {
            egui::Panel::top("toolbar").show(ui, |ui| {
                ui.add_space(4.0);
                self.toolbar(ui, &ctx);
                ui.add_space(4.0);
            });
        }
        if self.prefs.show_sidebar && !self.fullscreen {
            // the sidebar stays on the right in both languages (as in Python)
            egui::Panel::right("sidebar")
                .resizable(true)
                .default_size(240.0)
                .show(ui, |ui| self.sidebar(ui));
        }
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(Color32::from_rgb(8, 8, 11)))
            .show(ui, |ui| {
                let area = ui.max_rect();
                self.media_area(ui, &ctx, now);
                let show_bar = self.prefs.show_bar && !self.controls_hidden && self.index.is_some();
                if show_bar {
                    let bar = self.control_bar(ui, &ctx, now);
                    if bar.contains(ctx.input(|i| i.pointer.hover_pos().unwrap_or(Pos2::ZERO))) {
                        self.last_activity = now; // never hide the bar under the cursor
                    }
                }
                self.overlays(&ctx, area);
            });
        if self.format_window && self.kind() == Some(Kind::Video) {
            let mut open = true;
            egui::Window::new("format")
                .title_bar(false)
                .resizable(false)
                .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
                .open(&mut open)
                .show(&ctx, |ui| {
                    self.format_menu(ui);
                    if ui
                        .button(self.text(self.t("ratioCancel"), 14.0, Color32::WHITE))
                        .clicked()
                    {
                        self.format_window = false;
                    }
                });
            if !open {
                self.format_window = false;
            }
        }
        self.custom_ratio_dialog(&ctx);
        if (self.index, self.prefs.lang) != before {
            self.update_title(&ctx);
        }
        self.smoke_check(&ctx, now);
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        eframe::set_value(storage, "prefs", &self.prefs);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.stop_media();
        self.engine = None; // releases libVLC before the window goes away
    }
}

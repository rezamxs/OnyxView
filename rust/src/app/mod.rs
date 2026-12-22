//! The window: one mixed playlist (photos, GIFs, video, audio) with a sidebar,
//! and one floating glass bar, ported from `onyxview/app.py`.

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
use crate::lightmode::{self, DropWatch, LightPref};
use crate::logic::{self, AttemptGate, Click, ClickDetector, LaunchBatcher};
use crate::media::{self, Decoded};
use crate::native::{self, VideoHost};
use crate::playlist::{self, Kind};
use crate::resume::ResumeBook;
use crate::subtitles;
use crate::theme::{self, ACCENT};
use crate::thumbbook::ThumbBook;
use crate::vlc::{self, Engine, OpenOpts};

mod controls;
mod media_view;
mod native_view;
mod overlays;
mod playback;
mod sidebar;
mod workers;

use workers::{FsJob, FsResult, FsWorker, Icons, Loader, Thumbs};

pub const SPEED_STEPS: [f32; 9] = [0.25, 0.5, 0.75, 1.0, 1.25, 1.5, 2.0, 3.0, 4.0];
const THUMB_PX: u32 = 48;
const IDLE_HIDE_S: f64 = 3.0;
const FAIL_ADVANCE_S: f64 = 0.7;
const TOAST_S: f64 = 3.5;
const OPEN_DEBOUNCE_S: f64 = 0.2;

/// What the user chose and expects back next time (eframe storage).
#[derive(Clone, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Prefs {
    pub lang: Lang,
    pub volume: i32,
    pub muted: bool,
    pub looping: bool,
    pub auto_hide: bool,
    pub video_fill: bool,
    pub aspect_remember: bool,
    pub aspect: Aspect,
    pub custom_ratio: String,
    pub show_sidebar: bool,
    /// DXVA2 / D3D11VA through libVLC (one software retry when it fails)
    pub hw_decode: bool,
    pub light: LightPref,
    /// compatibility: decode frames into the app and draw them with egui
    /// instead of libVLC's own Direct3D output (the native default)
    pub video_in_app: bool,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            lang: Lang::En,
            volume: 85,
            muted: false,
            looping: false,
            auto_hide: true,
            video_fill: true,
            aspect_remember: false,
            aspect: Aspect::default(),
            custom_ratio: String::new(),
            show_sidebar: true,
            hw_decode: true,
            light: LightPref::Auto,
            video_in_app: false,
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

/// Playback of the current file as the UI saw it (GUI smoke report).
#[derive(Default)]
struct Perf {
    /// frames moved into the video texture (in-app drawing only)
    uploaded: u64,
    /// UI frames drawn while the video played
    ui_frames: u64,
    /// (UI clock s, media time ms, pictures libVLC displayed) at the first frame
    first: Option<(f64, i64, i64)>,
    /// time spent in our ui() and eframe's CPU time per frame (paint
    /// included), summed; the longest gap between two UI frames
    ui_s: f64,
    cpu_s: f64,
    last_ui: f64,
    max_gap_s: f64,
}

pub struct SmokeTest {
    pub report: PathBuf,
    pub after_s: f64,
    pub renderer: &'static str,
}

pub struct OnyxApp {
    prefs: Prefs,
    playlist: Vec<PathBuf>,
    playlist_keys: HashSet<String>,
    playlist_seq: u64,
    playlist_loading: bool,
    index: Option<usize>,
    current_file_size: Option<u64>,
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
    engine_busy: Option<Receiver<Result<Engine, String>>>,
    pending_media: Option<(u64, PathBuf, Kind, OpenOpts)>,
    media_active: bool,
    /// a frame was shown or time advanced since this file started
    media_progress: bool,
    video_tex: Option<TextureHandle>,
    video_size: [usize; 2],
    /// the main window (HWND) the native video window lives in
    main_hwnd: Option<isize>,
    /// libVLC's native output window (created with the first video)
    video_host: Option<Result<VideoHost, String>>,
    /// this frame: where the native picture goes, (frame, whole picture) in points
    video_place: Option<(Rect, Rect)>,
    /// the picture's real shape (frames can come padded, see Engine::source_size)
    video_aspect: (u32, u32),
    speed_idx: usize,
    seek_drag: Option<f32>,
    /// the file libVLC is playing and how it was opened
    media_path: Option<PathBuf>,
    open: OpenOpts,
    /// the one software retry after hardware decoding failed was used
    hw_retried: bool,
    resume: ResumeBook,
    drops: DropWatch,
    /// Auto light mode kicked in: stays on until the app closes
    light_session: bool,
    settings_open: bool,
    /// the frosted picture behind glass panels
    backdrop: theme::Backdrop,
    // workers
    fs_worker: FsWorker,
    loader: Loader,
    thumbs: Thumbs,
    book: ThumbBook<TextureHandle>,
    ipc_rx: Receiver<Vec<PathBuf>>,
    batcher: LaunchBatcher<PathBuf>,
    pending_open: Option<(f64, Vec<PathBuf>)>,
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
    /// the playlist's visible height last frame (re-scroll after a resize)
    sidebar_view_h: f32,
    format_window: bool,
    custom_mode: Option<&'static str>,
    custom_text: String,
    max_tex: u32,
    perf: Perf,
    smoke: Option<SmokeTest>,
    /// smoke run: the screenshot is saved (set from the renderer) / asked for at
    smoke_shot: Option<(Arc<std::sync::atomic::AtomicBool>, f64)>,
    ctx: egui::Context,
}

impl OnyxApp {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        initial: Vec<PathBuf>,
        ipc_rx: Receiver<Vec<PathBuf>>,
        smoke: Option<SmokeTest>,
    ) -> Self {
        let ctx = cc.egui_ctx.clone();
        install_fonts(&ctx);
        theme::apply(&ctx);
        ctx.send_viewport_cmd(ViewportCommand::SetTheme(egui::SystemTheme::Dark));
        let prefs: Prefs = cc
            .storage
            .and_then(|s| eframe::get_value(s, "prefs"))
            .unwrap_or_default();
        let resume: ResumeBook = cc
            .storage
            .and_then(|s| eframe::get_value(s, "resume"))
            .unwrap_or_default();
        let now = ctx.input(|i| i.time);
        let mut batcher = LaunchBatcher::new(1.5);
        batcher.start(&initial, now);
        let mut app = Self {
            prefs,
            playlist: Vec::new(),
            playlist_keys: HashSet::new(),
            playlist_seq: 0,
            playlist_loading: false,
            index: None,
            current_file_size: None,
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
            engine_busy: None,
            pending_media: None,
            media_active: false,
            media_progress: false,
            video_tex: None,
            video_size: [0, 0],
            main_hwnd: main_hwnd(cc),
            video_host: None,
            video_place: None,
            video_aspect: (0, 0),
            speed_idx: 3,
            seek_drag: None,
            media_path: None,
            open: OpenOpts::default(),
            hw_retried: false,
            resume,
            drops: DropWatch::default(),
            light_session: false,
            settings_open: false,
            backdrop: theme::Backdrop::default(),
            fs_worker: FsWorker::new(ctx.clone()),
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
            sidebar_view_h: 0.0,
            format_window: false,
            custom_mode: None,
            custom_text: String::new(),
            max_tex: 8192,
            perf: Perf::default(),
            smoke,
            smoke_shot: None,
            ctx: ctx.clone(),
        };
        // CI screenshots of the Persian layout
        if app.smoke.is_some() && std::env::var("ONYXVIEW_SMOKE_LANG").is_ok_and(|l| l == "fa") {
            app.prefs.lang = Lang::Fa;
        }
        if !app.prefs.aspect_remember {
            app.prefs.aspect = Aspect::default();
        }
        if !initial.is_empty() {
            app.open_paths(&initial);
        }
        app
    }

    pub(super) fn t(&self, key: &'static str) -> &'static str {
        tr(self.prefs.lang, key)
    }

    /// Text that may be Persian: laid out in visual order.
    pub(super) fn text(&self, s: &str, size: f32, color: Color32) -> WidgetText {
        bidi::job(s, FontId::proportional(size), color).into()
    }

    pub(super) fn kind(&self) -> Option<Kind> {
        self.index
            .and_then(|i| self.playlist.get(i))
            .map(|p| playlist::classify(p))
    }

    pub(super) fn update_title(&self, ctx: &egui::Context) {
        let app = tr(self.prefs.lang, "appName");
        let title = match self.index.and_then(|i| self.playlist.get(i)) {
            Some(p) => format!("{} — {app}", playlist_name(p)),
            None => app.to_string(),
        };
        ctx.send_viewport_cmd(ViewportCommand::Title(title));
    }

    pub(super) fn smoke_check(&mut self, ctx: &egui::Context, now: f64) {
        let Some(s) = &self.smoke else { return };
        if now < s.after_s {
            if now > s.after_s - 1.0 {
                self.last_activity = now; // the bar fully faded in for the screenshot
            }
            ctx.request_repaint_after(Duration::from_millis(200));
            return;
        }
        // never capture between two files: wait for the current video's
        // first picture (also when a switch came after the screenshot)
        let video = self.media_active && self.kind() == Some(Kind::Video);
        let first = self.perf.first.map(|f| f.0);
        if !native::smoke_capture_ready(video, first, now, s.after_s + 4.0) {
            self.smoke_shot = None;
            self.last_activity = now;
            ctx.request_repaint_after(Duration::from_millis(100));
            return;
        }
        // a screenshot of the window with the bar shown (CI artifact), then the report
        use std::sync::atomic::Ordering;
        match &self.smoke_shot {
            None => {
                self.last_activity = now; // show the bar if it had hidden itself
                let done = Arc::new(std::sync::atomic::AtomicBool::new(false));
                let (flag, path, wake) =
                    (done.clone(), s.report.with_extension("png"), ctx.clone());
                ctx.send_viewport_cmd(ViewportCommand::Screenshot(egui::ScreenshotCallback::new(
                    move |img| {
                        let rgba = img.as_raw().to_vec();
                        let shot = image::RgbaImage::from_raw(
                            img.width() as u32,
                            img.height() as u32,
                            rgba,
                        );
                        if let Some(Err(e)) = shot.map(|i| i.save(&path)) {
                            log::warn!("smoke screenshot: {e}");
                        }
                        flag.store(true, Ordering::SeqCst);
                        wake.request_repaint();
                    },
                )));
                self.smoke_shot = Some((done, now));
                ctx.request_repaint();
                return;
            }
            Some((done, at)) if !done.load(Ordering::SeqCst) && now - at < 3.0 => {
                ctx.request_repaint_after(Duration::from_millis(100));
                return;
            }
            _ => {}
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
        // real-time check: media time against the UI clock since the first frame
        let perf = match (&self.engine, self.perf.first) {
            (Some(Ok(e)), Some((t0, m0, shown0))) if self.media_active => {
                let (wall, media) = (now - t0, (e.time() - m0) as f64 / 1000.0);
                let (shown, lost) = e.frame_stats().unwrap_or((0, 0));
                serde_json::json!({
                    "seconds": wall,
                    "clock_rate": if wall > 0.0 { media / wall } else { 0.0 },
                    // pictures libVLC put on the screen (both outputs)
                    "displayed_fps": (shown - shown0) as f64 / wall.max(0.001),
                    "displayed": shown,
                    "uploaded_fps": self.perf.uploaded as f64 / wall.max(0.001),
                    "ui_fps": self.perf.ui_frames as f64 / wall.max(0.001),
                    "ui_ms": 1000.0 * self.perf.ui_s / self.perf.ui_frames.max(1) as f64,
                    "frame_cpu_ms": 1000.0 * self.perf.cpu_s / self.perf.ui_frames.max(1) as f64,
                    "max_gap_ms": 1000.0 * self.perf.max_gap_s,
                    "lost_pictures": lost,
                    "frame_cap": self.frame_cap(ctx),
                    "timing": e.timing(),
                })
            }
            _ => serde_json::Value::Null,
        };
        let mut failed: Vec<usize> = self.failed.iter().copied().collect();
        failed.sort_unstable();
        let report = serde_json::json!({
            "renderer": s.renderer,
            "playlist": self.playlist.iter().map(|p| playlist_name(p)).collect::<Vec<_>>(),
            "index": self.index,
            "failed": failed,
            "view": view,
            // the picture's size: RGBA frames drawn by the app, or (native
            // output) the video's own size libVLC reports
            "video_frame": if self.native_video() {
                [self.video_aspect.0 as usize, self.video_aspect.1 as usize]
            } else {
                self.video_size
            },
            "output": match &self.engine {
                Some(Ok(e)) => match e.output() {
                    vlc::Output::Native(_) => "native",
                    vlc::Output::Memory => "memory",
                },
                _ => "none",
            },
            "native_window": self.video_host.as_ref().map(|h| match h {
                Ok(h) => if h.shown() { "shown".to_string() } else { "hidden".to_string() },
                Err(e) => e.clone(),
            }),
            "screen": self.screen_check(s.report.with_extension("screen.png")),
            // libVLC's statistics for the current file (pictures displayed /
            // lost), and where Windows has the windows: libVLC's own video
            // window must sit inside ours, never as a separate top-level one
            "vlc_stats": match &self.engine {
                Some(Ok(e)) if self.media_active => e.frame_stats().map(|(shown, lost)| serde_json::json!({"displayed": shown, "lost": lost})),
                _ => None,
            },
            "windows": serde_json::json!({
                "children": self.main_hwnd.map(native::window_tree).unwrap_or_default(),
                "top_level": native::process_windows(),
            }),
            "perf": perf,
            "dark_theme": theme::is_dark(ctx),
            "button_fill": format!("{:?}", theme::button_fill(ctx).to_array()),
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

/// The main window's HWND (None off Windows or when eframe has none).
fn main_hwnd(cc: &eframe::CreationContext<'_>) -> Option<isize> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    match cc.window_handle().ok()?.as_raw() {
        RawWindowHandle::Win32(h) => Some(h.hwnd.get()),
        _ => None,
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
            "../../assets/Vazirmatn-Regular.ttf"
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
        let ctx = ui.ctx().clone();
        let now = ctx.input(|i| i.time);
        self.max_tex = ctx.input(|i| i.max_texture_side) as u32;
        let before = (self.index, self.prefs.lang);
        let started = std::time::Instant::now();
        if self.perf.first.is_some() {
            let p = &mut self.perf;
            p.ui_frames += 1;
            p.cpu_s += frame.info().cpu_usage.unwrap_or(0.0) as f64;
            if p.last_ui > 0.0 {
                p.max_gap_s = p.max_gap_s.max(now - p.last_ui);
            }
            p.last_ui = now;
        }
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

        if self.prefs.show_sidebar && !self.fullscreen {
            // the sidebar stays on the right in both languages (as in Python)
            egui::Panel::right("sidebar")
                .resizable(true)
                .default_size(240.0)
                .frame(
                    egui::Frame::new()
                        .fill(Color32::from_rgb(8, 8, 11))
                        .inner_margin(8),
                )
                .show(ui, |ui| {
                    theme::card().show(ui, |ui| self.sidebar(ui));
                });
        }
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(Color32::from_rgb(8, 8, 11)))
            .show(ui, |ui| {
                let area = ui.max_rect();
                self.media_area(ui, &ctx, now);
                let hover = ctx.input(|i| i.pointer.hover_pos().unwrap_or(Pos2::ZERO));
                // the one bar: also on the welcome page (Open / Folder)
                if !self.controls_hidden && self.control_bar(ui, &ctx, now).contains(hover) {
                    self.last_activity = now; // never hide the bar under the cursor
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
        self.settings_window(&ctx);
        self.sync_video_window(&ctx);
        if (self.index, self.prefs.lang) != before {
            self.update_title(&ctx);
        }
        self.smoke_check(&ctx, now);
        if self.perf.first.is_some() {
            self.perf.ui_s += started.elapsed().as_secs_f64();
        }
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        self.remember_position();
        eframe::set_value(storage, "prefs", &self.prefs);
        eframe::set_value(storage, "resume", &self.resume);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        // Wait for any in-flight engine init/stop so libVLC shuts down cleanly
        // before the native child window is destroyed.
        if let Some(rx) = self.engine_busy.take()
            && let Ok(res) = rx.recv()
        {
            self.engine = Some(res);
        }
        self.pending_media = None;
        self.stop_media_sync();
        self.engine = None; // releases libVLC before its window goes away
        self.video_host = None;
    }
}

//! CI self-test of the BUILT app, like `onyxview/selftest.py`:
//! `ONYXVIEW_SELFTEST=<report.json> OnyxView.exe <folder>` decodes every image
//! and plays every video/audio file of the folder through the shipped
//! decoders and the bundled libVLC, writes a JSON report and exits
//! (0 = all good). Files named `broken*` must FAIL cleanly; all others must
//! work. Video frames must arrive as non-flat RGBA that fits the screen; see
//! `check_media` for the per-file checks (through vmem: the frames are
//! inspected). `perf-*` files are played for real through libVLC's NATIVE
//! output into a window, as the app plays them, to check that playback keeps
//! real time (see `check_realtime`). Never used by a normal launch.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use serde_json::{Map, Value, json};

use crate::lightmode;
use crate::media;
use crate::native::HeadlessWindow;
use crate::playlist::{self, Kind};
use crate::subtitles;
use crate::vlc::{Engine, Frame, OpenOpts, Output, State};

/// What one playback showed.
#[derive(Default)]
struct Played {
    detail: String,
    /// (width, height) of the last RGBA frame
    frame: Option<(usize, usize)>,
    audio_tracks: usize,
    sub_tracks: usize,
}

/// A frame that is the right size for its buffer and not one flat colour.
fn check_frame(f: &Frame) -> Result<(), String> {
    if f.width == 0 || f.height == 0 || f.pixels.len() != f.width * f.height {
        return Err(format!(
            "bad RGBA frame {}x{} ({} bytes)",
            f.width,
            f.height,
            f.rgba().len()
        ));
    }
    let px = f.rgba().as_chunks::<4>().0;
    let first = px[0];
    if px.iter().all(|p| *p == first) {
        return Err(format!("flat frame {}x{} ({first:?})", f.width, f.height));
    }
    Ok(())
}

/// Play `path` until a frame (video) or playback (audio) shows it works, or
/// libVLC reports an error / an end without anything played.
fn try_play(
    engine: &mut Engine,
    frames: &AtomicUsize,
    path: &Path,
    video: bool,
    opts: &OpenOpts,
) -> Result<Played, String> {
    frames.store(0, Ordering::SeqCst);
    // one line per attempt: a crash inside libVLC leaves the last one in the log
    log::info!(
        "self-test: {} (hw {}, light {}, {} subtitle file(s))",
        path.display(),
        opts.hw,
        opts.light,
        opts.subs.len()
    );
    engine.play(path, opts)?;
    let start = Instant::now();
    let mut played = false;
    let mut out = Played::default();
    while start.elapsed() < Duration::from_secs(15) {
        std::thread::sleep(Duration::from_millis(50));
        engine.attach_subs();
        let state = engine.state();
        // like the app: time moved, or libVLC knew the length (a fast dummy
        // audio output can finish a short file before the time ever updates)
        played |= engine.time() > 0 || engine.length() > 0;
        if let Some(f) = engine.take_frame() {
            check_frame(&f)?;
            out.frame = Some((f.width, f.height));
        }
        let got_frame = frames.load(Ordering::SeqCst) > 0;
        match state {
            State::Error => return Err("libVLC reported an error".into()),
            State::Ended if video && !got_frame => {
                return Err(format!(
                    "ended without a frame (length {} ms, time {} ms, displayed/lost {:?})",
                    engine.length(),
                    engine.time(),
                    engine.frame_stats()
                ));
            }
            State::Ended if !played && !video => return Err("ended without playing".into()),
            _ if (video && got_frame && out.frame.is_some()) || (!video && played) => {
                // Tracks are listed once the demuxer has seen them, and sidecar
                // subtitles only once attached (state Playing + a video
                // track) and added by libVLC's input thread: poll until the
                // counts settle instead of guessing a delay.
                log::info!("self-test: playing, reading tracks");
                let settle = Instant::now();
                let mut last = (usize::MAX, usize::MAX);
                let mut stable_since = Instant::now();
                while settle.elapsed() < Duration::from_secs(3) {
                    engine.attach_subs();
                    let counts = (
                        engine.audio_tracks().iter().filter(|t| t.id >= 0).count(),
                        engine.sub_tracks().iter().filter(|t| t.id >= 0).count(),
                    );
                    if counts != last {
                        (last, stable_since) = (counts, Instant::now());
                    }
                    let subs_in = opts.subs.is_empty() || counts.1 > 0;
                    if !engine.subs_pending()
                        && subs_in
                        && stable_since.elapsed() >= Duration::from_millis(400)
                    {
                        break;
                    }
                    if matches!(engine.state(), State::Ended | State::Error) {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(50));
                }
                (out.audio_tracks, out.sub_tracks) = last;
                log::info!(
                    "self-test: tracks after {} ms: {} audio, {} subtitle (pending subtitles: {})",
                    settle.elapsed().as_millis(),
                    last.0,
                    last.1,
                    engine.subs_pending()
                );
                let (w, h) = engine.source_size();
                engine.stop();
                out.detail = if video {
                    format!("{w}x{h}, {} frame(s)", frames.load(Ordering::SeqCst))
                } else {
                    "playing".into()
                };
                return Ok(out);
            }
            State::Ended => break,
            _ => {}
        }
    }
    engine.stop();
    if played && !video {
        out.detail = "played".into();
        Ok(out)
    } else {
        Err(format!(
            "no playback within 15 s (state {:?})",
            engine.state()
        ))
    }
}

/// The screen the self-test pretends to have: the 1366x768 laptop the
/// stutter was reported on (a 1080p film is scaled down while converting).
const SCREEN: (u32, u32) = (1366, 768);

/// `perf-1080p24.mp4` -> 24.0, `perf-2160p30.mp4` -> 30.0 (the frame rate the sample was made with)
fn nominal_fps(name: &str) -> Option<f64> {
    name.split(['.', '-']).find_map(|part| {
        let (lines, fps) = part.split_once('p')?;
        lines.parse::<u32>().ok()?;
        fps.parse().ok()
    })
}

/// Play `path` for real (with sound through the dummy output, like a film)
/// through libVLC's NATIVE output into a `screen`-sized window, as the app
/// plays it, for `secs` after its first displayed picture, and check that it
/// keeps real time on libVLC's own clock and statistics: media clock >= 0.95x
/// the wall clock, pictures displayed >= `min_fps_share` of the nominal
/// rate, at most 5 % lost (libVLC's count of late/dropped pictures). The
/// numbers go into the report either way.
fn check_realtime(
    engine: &mut Engine,
    window: &mut Option<Result<HeadlessWindow, String>>,
    path: &Path,
    screen: (u32, u32),
    secs: f64,
    min_fps_share: f64,
) -> Result<String, String> {
    let name = playlist::display_name(path).to_lowercase();
    let fps = nominal_fps(&name).ok_or_else(|| format!("{name}: no frame rate in the name"))?;
    let hwnd = window
        .get_or_insert_with(|| HeadlessWindow::new(screen.0 as i32, screen.1 as i32))
        .as_ref()
        .map_err(Clone::clone)?
        .hwnd();
    engine.set_output(Output::Native(hwnd));
    let opts = OpenOpts {
        hw: true, // as the app opens it; no GPU on CI = libVLC decodes in software
        ..Default::default()
    };
    log::info!(
        "self-test: real-time {} (native output, {screen:?})",
        path.display()
    );
    let r = engine.play(path, &opts).and_then(|()| {
        let start = Instant::now();
        // the clock starts at the first picture shown (opening and buffering do not count)
        loop {
            let shown = engine.frame_stats().map_or(0, |s| s.0);
            if shown > 0 && engine.time() > 0 {
                break Ok(());
            }
            if start.elapsed() > Duration::from_secs(15) || engine.state() == State::Error {
                break Err(format!(
                    "no picture shown within 15 s (state {:?}, stats {:?})",
                    engine.state(),
                    engine.frame_stats()
                ));
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    });
    if let Err(e) = r {
        engine.stop();
        engine.set_output(Output::Memory);
        return Err(e);
    }
    let (t0, m0) = (Instant::now(), engine.time());
    let (shown0, lost0) = engine.frame_stats().unwrap_or((0, 0));
    while t0.elapsed().as_secs_f64() < secs && engine.state() != State::Ended {
        std::thread::sleep(Duration::from_millis(20));
    }
    let wall = t0.elapsed().as_secs_f64();
    let media = (engine.time() - m0) as f64 / 1000.0;
    let (shown, lost) = engine.frame_stats().unwrap_or((0, 0));
    let (src_w, src_h) = engine.source_size();
    engine.stop();
    engine.set_output(Output::Memory);
    let lost = lost - lost0;
    let rate = media / wall;
    let got_fps = (shown - shown0) as f64 / wall;
    let detail = format!(
        "native output, {wall:.1} s: clock {rate:.3}x, {got_fps:.1}/{fps} fps displayed, \
         {lost} lost of {shown}, video {src_w}x{src_h} in a {}x{} window",
        screen.0, screen.1
    );
    log::info!("self-test: {name}: {detail}");
    let mut bad = Vec::new();
    if rate < 0.95 {
        bad.push(format!("media clock ran at {rate:.3}x real time"));
    }
    if got_fps < fps * min_fps_share {
        bad.push(format!("only {got_fps:.1} of {fps} fps displayed"));
    }
    if lost as f64 > 0.05 * (shown.max(1) as f64) {
        bad.push(format!("{lost} pictures lost"));
    }
    if bad.is_empty() {
        Ok(detail)
    } else {
        Err(format!("{} ({detail})", bad.join(", ")))
    }
}

/// Play one video/audio file the way the app opens it and check what the
/// file name promises: `tracks*` has 2+ audio and 2+ subtitle tracks, a
/// sidecar subtitle shows up as a track, `*4k*` is delivered at its own size
/// and again at most 1280 px in light mode.
fn check_media(
    engine: &mut Engine,
    window: &mut Option<Result<HeadlessWindow, String>>,
    frames: &AtomicUsize,
    path: &Path,
    video: bool,
) -> Result<String, String> {
    let name = playlist::display_name(path).to_lowercase();
    let subs = if video {
        subtitles::sidecars(path)
    } else {
        Vec::new()
    };
    let mut opts = OpenOpts {
        sub_encoding: subtitles::encoding_for(&subs),
        subs: subs.clone(),
        hw: video,
        ..Default::default()
    };
    if name.starts_with("perf-") {
        // 1080p on the reported 1366x768 laptop screen; 4K on a 1080p screen
        // (one window for both, at the laptop's size)
        return if name.contains("2160p") {
            check_realtime(engine, window, path, SCREEN, 6.0, 0.8)
        } else {
            check_realtime(engine, window, path, SCREEN, 10.0, 0.9)
        };
    }
    engine.set_max_size(SCREEN.0, SCREEN.1);
    let p = match try_play(engine, frames, path, video, &opts) {
        Ok(p) => p,
        Err(e) if opts.hw => {
            // the app's rule: one retry in software
            log::warn!("{name}: hardware decoding failed ({e}), retrying in software");
            opts.hw = false;
            try_play(engine, frames, path, video, &opts)?
        }
        Err(e) => return Err(e),
    };
    let mut detail = p.detail.clone();
    if !subs.is_empty() {
        let names: Vec<String> = subs.iter().map(|s| playlist::display_name(s)).collect();
        detail += &format!(", sidecars {names:?}");
        if p.sub_tracks == 0 {
            return Err(format!("sidecar subtitles {names:?} were not loaded"));
        }
    }
    if name.starts_with("tracks") {
        detail += &format!(
            ", {} audio / {} subtitle tracks",
            p.audio_tracks, p.sub_tracks
        );
        if p.audio_tracks < 2 || p.sub_tracks < 2 {
            return Err(format!(
                "expected 2+ audio and 2+ subtitle tracks, got {} / {}",
                p.audio_tracks, p.sub_tracks
            ));
        }
    }
    if let Some((w, h)) = p.frame {
        detail += &format!(", RGBA {w}x{h}");
    }
    if video && name.contains("4k") {
        // scaled to the screen while converting, aspect kept
        if p.frame
            .is_none_or(|(w, h)| w < 1300 || w > SCREEN.0 as usize || h > SCREEN.1 as usize)
        {
            return Err(format!("4K frames not fitted to {SCREEN:?}: {:?}", p.frame));
        }
        let light = lightmode::LIGHT_MAX_SIDE;
        engine.set_max_size(light, light);
        opts.light = true;
        let light = try_play(engine, frames, path, video, &opts)?;
        match light.frame {
            Some((w, h)) if w.max(h) <= lightmode::LIGHT_MAX_SIDE as usize => {
                detail += &format!(", light mode {w}x{h}")
            }
            f => return Err(format!("light mode frame not capped: {f:?}")),
        }
    }
    Ok(detail)
}

pub fn run(inputs: &[PathBuf], report: &Path) -> ExitCode {
    let list = playlist::build_playlist(inputs);
    let mut problems: Vec<String> = Vec::new();
    let mut files = Map::new();
    let frames = Arc::new(AtomicUsize::new(0));
    let counter = frames.clone();
    let mut engine = Engine::new(move || {
        counter.fetch_add(1, Ordering::SeqCst);
    });
    // the native output's window, made for the first perf-* file
    let mut window = None;
    let vlc = match &engine {
        Ok(_) => "ok".to_string(),
        Err(e) => {
            problems.push(format!("libVLC: {e}"));
            e.clone()
        }
    };
    for path in &list {
        let name = playlist::display_name(path);
        let kind = playlist::classify(path);
        let result = match kind {
            Kind::Image | Kind::Animated => {
                media::decode(path, kind == Kind::Animated, 8192).map(|d| match d {
                    media::Decoded::Still(img) => format!("{}x{}", img.width(), img.height()),
                    media::Decoded::Anim(f) => format!("{} frames", f.len()),
                })
            }
            Kind::Video | Kind::Audio => match engine.as_mut() {
                Ok(e) => check_media(e, &mut window, &frames, path, kind == Kind::Video),
                Err(e) => Err(e.clone()),
            },
            Kind::Unsupported => continue,
        };
        let expect_fail = name.to_lowercase().starts_with("broken");
        match (&result, expect_fail) {
            (Ok(d), true) => problems.push(format!("{name} should have failed but gave {d}")),
            (Err(e), false) => problems.push(format!("{name}: {e}")),
            _ => {}
        }
        files.insert(name, json!({"kind": kind.as_str(), "ok": result.is_ok(), "detail": result.unwrap_or_else(|e| e)}));
    }
    if files.is_empty() {
        problems.push("no media files were opened".into());
    }
    let ok = problems.is_empty();
    let out = json!({"ok": ok, "vlc": vlc, "files": Value::Object(files), "problems": problems});
    let text = serde_json::to_string_pretty(&out).unwrap_or_default();
    if let Err(e) = std::fs::write(report, &text) {
        log::error!("self-test report could not be written: {e}");
        return ExitCode::FAILURE;
    }
    drop(engine); // libVLC first, then the window it drew into
    drop(window);
    if ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_rate_from_the_sample_name() {
        assert_eq!(nominal_fps("perf-1080p24.mp4"), Some(24.0));
        assert_eq!(nominal_fps("perf-2160p30.mp4"), Some(30.0));
        assert_eq!(nominal_fps("clip.mp4"), None);
    }
}

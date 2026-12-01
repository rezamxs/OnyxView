//! CI self-test of the BUILT app, like `onyxview/selftest.py`:
//! `ONYXVIEW_SELFTEST=<report.json> OnyxView.exe <folder>` decodes every image
//! and plays every video/audio file of the folder through the shipped
//! decoders and the bundled libVLC, writes a JSON report and exits
//! (0 = all good). Files named `broken*` must FAIL cleanly; all others must
//! work. Video frames must arrive as full-size, non-flat RGBA; see
//! `check_media` for the per-file checks. Never used by a normal launch.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use serde_json::{Map, Value, json};

use crate::lightmode;
use crate::media;
use crate::playlist::{self, Kind};
use crate::subtitles;
use crate::vlc::{Engine, Frame, OpenOpts, State};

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
    if f.width == 0 || f.height == 0 || f.rgba.len() != f.width * f.height * 4 {
        return Err(format!(
            "bad RGBA frame {}x{} ({} bytes)",
            f.width,
            f.height,
            f.rgba.len()
        ));
    }
    let px = f.rgba.as_chunks::<4>().0;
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

/// Play one video/audio file the way the app opens it and check what the
/// file name promises: `tracks*` has 2+ audio and 2+ subtitle tracks, a
/// sidecar subtitle shows up as a track, `*4k*` is delivered at its own size
/// and again at most 1280 px in light mode.
fn check_media(
    engine: &mut Engine,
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
        sub_encoding: subs.first().and_then(|s| subtitles::file_encoding(s)),
        subs: subs.clone(),
        hw: video,
        ..Default::default()
    };
    engine.set_max_side(8192);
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
        if p.frame.is_none_or(|(w, _)| w < 3000) {
            return Err(format!("4K frames came scaled down: {:?}", p.frame));
        }
        engine.set_max_side(lightmode::LIGHT_MAX_SIDE);
        opts.light = true;
        let light = try_play(engine, frames, path, video, &opts)?;
        match light.frame {
            Some((w, h)) if w.max(h) <= lightmode::LIGHT_MAX_SIDE as usize => {
                detail += &format!(", light mode {w}x{h}")
            }
            f => return Err(format!("light mode frame not capped: {f:?}")),
        }
        engine.set_max_side(8192);
    }
    Ok(detail)
}

pub fn run(args: &[String], report: &Path) -> ExitCode {
    let inputs: Vec<PathBuf> = args.iter().map(PathBuf::from).collect();
    let list = playlist::build_playlist(&inputs);
    let mut problems: Vec<String> = Vec::new();
    let mut files = Map::new();
    let frames = Arc::new(AtomicUsize::new(0));
    let counter = frames.clone();
    let mut engine = Engine::new(move || {
        counter.fetch_add(1, Ordering::SeqCst);
    });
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
                Ok(e) => check_media(e, &frames, path, kind == Kind::Video),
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
    drop(engine);
    if ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

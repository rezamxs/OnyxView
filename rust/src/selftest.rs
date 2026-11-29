//! CI self-test of the BUILT app, like `onyxview/selftest.py`:
//! `ONYXVIEW_SELFTEST=<report.json> OnyxView.exe <folder>` decodes every image
//! and plays every video/audio file of the folder through the shipped
//! decoders and the bundled libVLC, writes a JSON report and exits
//! (0 = all good). Files named `broken*` must FAIL cleanly; all others must
//! work. Never used by a normal launch.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use serde_json::{Map, Value, json};

use crate::media;
use crate::playlist::{self, Kind};
use crate::vlc::{Engine, State};

/// Play `path` until a frame (video) or playback (audio) shows it works, or
/// libVLC reports an error / an end without anything played.
fn try_play(
    engine: &mut Engine,
    frames: &AtomicUsize,
    path: &Path,
    video: bool,
) -> Result<String, String> {
    frames.store(0, Ordering::SeqCst);
    engine.play(path)?;
    let start = Instant::now();
    let mut played = false;
    while start.elapsed() < Duration::from_secs(15) {
        std::thread::sleep(Duration::from_millis(50));
        let state = engine.state();
        // like the app: time moved, or libVLC knew the length (a fast dummy
        // audio output can finish a short file before the time ever updates)
        played |= engine.time() > 0 || engine.length() > 0;
        let got_frame = frames.load(Ordering::SeqCst) > 0;
        match state {
            State::Error => return Err("libVLC reported an error".into()),
            State::Ended if video && !got_frame => return Err("ended without a frame".into()),
            State::Ended if !played && !video => return Err("ended without playing".into()),
            _ if (video && got_frame) || (!video && played) => {
                let (w, h) = engine.source_size();
                engine.stop();
                return Ok(if video {
                    format!("{w}x{h}, {} frame(s)", frames.load(Ordering::SeqCst))
                } else {
                    "playing".into()
                });
            }
            State::Ended => break,
            _ => {}
        }
    }
    engine.stop();
    if played {
        Ok("played".into())
    } else {
        Err(format!(
            "no playback within 15 s (state {:?})",
            engine.state()
        ))
    }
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
                Ok(e) => try_play(e, &frames, path, kind == Kind::Video),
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

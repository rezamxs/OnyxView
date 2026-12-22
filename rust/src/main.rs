#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")] // no console window

use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::mpsc::channel;
use std::sync::{Arc, OnceLock};

use onyxview::{app, ipc, logging, selftest, vlc};

fn main() -> ExitCode {
    logging::migrate_legacy_data();
    vlc::set_plugin_path(); // before any thread exists
    logging::init();
    // args_os: a path from Explorer need not be valid Unicode (args() panics)
    let args: Vec<PathBuf> = std::env::args_os()
        .skip(1)
        .filter(|a| !a.to_string_lossy().trim().is_empty())
        .map(PathBuf::from)
        .collect();

    // CI: headless decode/playback checks of the BUILT app (never set normally)
    if let Ok(report) = std::env::var("ONYXVIEW_SELFTEST") {
        return selftest::run(&args, report.as_ref());
    }

    // started again by an instance whose OpenGL failed (see below)
    let relaunched = std::env::var_os(RELAUNCHED).is_some();
    // Already running: hand our files over (or just raise it) and exit.
    if !relaunched && ipc::forward(&args) {
        return ExitCode::SUCCESS;
    }
    let (tx, rx) = channel();
    let ctx_slot: Arc<OnceLock<eframe::egui::Context>> = Arc::default();
    // Listen BEFORE the window is built: Explorer starts all siblings of a
    // multi-select "Open with" at once, and they must find this instance.
    // A relaunch waits (up to 3 s) for the instance that started it to exit.
    let mut listening = false;
    for _ in 0..if relaunched { 30 } else { 1 } {
        let wake = ctx_slot.clone();
        listening = ipc::listen(tx.clone(), move || {
            if let Some(c) = wake.get() {
                c.request_repaint();
            }
        })
        .is_some();
        if listening {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    if !listening && !relaunched && ipc::forward(&args) {
        return ExitCode::SUCCESS; // lost the race to a sibling
    }

    let smoke = std::env::var("ONYXVIEW_SMOKE").ok();
    // glow (OpenGL) first: it runs on old GPUs without DirectX 12/Vulkan;
    // wgpu (DirectX 12, or WARP in software) when OpenGL is unavailable.
    let mut renderers = vec![eframe::Renderer::Glow, eframe::Renderer::Wgpu];
    if std::env::var("ONYXVIEW_RENDERER").is_ok_and(|r| r.eq_ignore_ascii_case("wgpu")) {
        renderers.remove(0);
    }
    // taken by whichever renderer gets as far as creating the app
    let rx = Arc::new(std::sync::Mutex::new(Some(rx)));
    for renderer in renderers {
        let name = if renderer == eframe::Renderer::Glow {
            "glow"
        } else {
            "wgpu"
        };
        let icon = eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon.png"))
            .unwrap_or_default();
        let options = eframe::NativeOptions {
            renderer,
            persistence_path: Some(logging::persistence_path()),
            viewport: eframe::egui::ViewportBuilder::default()
                .with_title("OnyxView")
                .with_inner_size([1100.0, 720.0])
                .with_min_inner_size([360.0, 240.0])
                .with_drag_and_drop(true)
                .with_icon(Arc::new(icon)),
            ..Default::default()
        };
        let (args, slot, smoke) = (args.clone(), ctx_slot.clone(), smoke.clone());
        let rx = rx.clone();
        let result = eframe::run_native(
            "OnyxView",
            options,
            Box::new(move |cc| {
                let _ = slot.set(cc.egui_ctx.clone());
                let smoke = smoke.map(|report| app::SmokeTest {
                    report: report.into(),
                    after_s: std::env::var("ONYXVIEW_SMOKE_SECONDS")
                        .ok()
                        .and_then(|s| s.parse().ok())
                        .unwrap_or(6.0),
                    renderer: name,
                });
                let rx = rx
                    .lock()
                    .ok()
                    .and_then(|mut r| r.take())
                    .ok_or("no launch channel")?;
                Ok(Box::new(app::OnyxApp::new(cc, args, rx, smoke)))
            }),
        );
        match result {
            Ok(()) => return ExitCode::SUCCESS,
            Err(e) => log::error!("the {name} renderer failed: {e}"),
        }
        // A second renderer in the SAME process gets its repaints late: CI
        // measured 4 fps for wgpu after a failed OpenGL start, 29 fps for
        // wgpu in a fresh process. So start a fresh process on wgpu.
        if renderer == eframe::Renderer::Glow {
            let child = std::env::current_exe().and_then(|exe| {
                std::process::Command::new(exe)
                    .args(std::env::args_os().skip(1))
                    .env("ONYXVIEW_RENDERER", "wgpu")
                    .env(RELAUNCHED, "1")
                    .spawn()
            });
            match child {
                Ok(_) => return ExitCode::SUCCESS, // frees the single-instance pipe for it
                Err(e) => log::error!("could not restart on wgpu: {e}"),
            }
        }
    }
    ExitCode::FAILURE
}

/// Set for the process an instance starts on wgpu after its OpenGL failed.
const RELAUNCHED: &str = "ONYXVIEW_RELAUNCHED";

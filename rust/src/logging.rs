//! Diagnostic log, as in `onyxview/logsetup.py`: %LOCALAPPDATA%\OnyxView\onyxview.log,
//! rotated at 512 KB with two backups; `ONYXVIEW_LOG=debug` for verbose output;
//! panics are logged (a windowed exe has no console to show them).

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::PathBuf;

use parking_lot::Mutex;

const MAX_BYTES: u64 = 512_000;
const BACKUPS: u32 = 2;

pub fn log_path() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            std::env::var_os("HOME")
                .map(PathBuf::from)
                .unwrap_or_default()
                .join(".local")
                .join("state")
        });
    base.join("OnyxView").join("onyxview.log")
}

struct FileLog {
    path: PathBuf,
    file: Mutex<Option<File>>,
}

impl FileLog {
    fn rotate(&self, slot: &mut Option<File>) {
        *slot = None;
        for i in (1..BACKUPS).rev() {
            let _ = std::fs::rename(
                self.path.with_extension(format!("log.{i}")),
                self.path.with_extension(format!("log.{}", i + 1)),
            );
        }
        let _ = std::fs::rename(&self.path, self.path.with_extension("log.1"));
        *slot = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)
            .ok();
    }
}

impl log::Log for FileLog {
    fn enabled(&self, m: &log::Metadata) -> bool {
        m.level() <= log::max_level() && m.target().starts_with("onyxview")
    }
    fn log(&self, r: &log::Record) {
        if !self.enabled(r.metadata()) {
            return;
        }
        let mut slot = self.file.lock();
        if slot
            .as_ref()
            .and_then(|f| f.metadata().ok())
            .is_some_and(|m| m.len() > MAX_BYTES)
        {
            self.rotate(&mut slot);
        }
        if let Some(f) = slot.as_mut() {
            let secs = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0);
            let _ = writeln!(f, "{secs} {} {}: {}", r.level(), r.target(), r.args());
        }
    }
    fn flush(&self) {
        if let Some(f) = self.file.lock().as_mut() {
            let _ = f.flush();
        }
    }
}

pub fn init() {
    let path = log_path();
    let file = path
        .parent()
        .and_then(|d| std::fs::create_dir_all(d).ok())
        .and_then(|_| {
            OpenOptions::new()
                .create(true)
                .append(true)
                .open(&path)
                .ok()
        });
    let debug = std::env::var("ONYXVIEW_LOG").is_ok_and(|v| v.trim().eq_ignore_ascii_case("debug"));
    if log::set_boxed_logger(Box::new(FileLog {
        path,
        file: Mutex::new(file),
    }))
    .is_ok()
    {
        log::set_max_level(if debug {
            log::LevelFilter::Debug
        } else {
            log::LevelFilter::Info
        });
    }
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        log::error!(
            "panic: {info}\n{}",
            std::backtrace::Backtrace::force_capture()
        );
        log::logger().flush();
        default_hook(info);
    }));
}

//! Diagnostic log and persistent data directory:
//! `%APPDATA%\OnyxView\onyxview.log` (rotated at 512 KB with two backups) and
//! `%APPDATA%\OnyxView\data\app.ron` (settings + resume positions).
//! `ONYXVIEW_LOG=debug` enables verbose logging; panics are logged because a
//! windowed exe has no console.

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use parking_lot::Mutex;

const MAX_BYTES: u64 = 512_000;
const BACKUPS: u32 = 2;

/// Per-user roaming data directory (`%APPDATA%\OnyxView` on Windows).
pub fn data_dir() -> PathBuf {
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            std::env::var_os("XDG_DATA_HOME")
                .map(PathBuf::from)
                .unwrap_or_else(|| {
                    std::env::var_os("HOME")
                        .map(PathBuf::from)
                        .unwrap_or_default()
                        .join(".local")
                        .join("share")
                })
        });
    base.join("OnyxView")
}

/// Legacy log directory used by v2.0.0 (`%LOCALAPPDATA%\OnyxView`).
fn legacy_local_dir() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA").map(|d| PathBuf::from(d).join("OnyxView"))
}

pub fn log_path() -> PathBuf {
    data_dir().join("onyxview.log")
}

pub fn persistence_path() -> PathBuf {
    data_dir().join("data").join("app.ron")
}

fn copy_if_missing(src: &Path, dst: &Path) {
    if !src.is_file() || dst.exists() {
        return;
    }
    if let Some(parent) = dst.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::copy(src, dst);
}

/// Copy legacy settings/resume/log files into `%APPDATA%\OnyxView` when the
/// destination does not exist yet (never overwrites newer data, never deletes
/// the originals).
pub fn migrate_legacy_data() {
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf));
    let dst_dir = data_dir();
    let dst_log = dst_dir.join("onyxview.log");
    let dst_ron = dst_dir.join("data").join("app.ron");
    migrate_from(
        exe_dir.as_deref(),
        legacy_local_dir().as_deref(),
        &dst_ron,
        &dst_log,
    );
}

fn migrate_from(exe_dir: Option<&Path>, local_dir: Option<&Path>, dst_ron: &Path, dst_log: &Path) {
    if let Some(exe) = exe_dir {
        copy_if_missing(&exe.join("data").join("app.ron"), dst_ron);
        copy_if_missing(&exe.join("app.ron"), dst_ron);
        copy_if_missing(&exe.join("onyxview.log"), dst_log);
    }
    if let Some(local) = local_dir {
        copy_if_missing(&local.join("onyxview.log"), dst_log);
    }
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
            let dur = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default();
            let _ = writeln!(
                f,
                "{}.{:03} {} {}: {}",
                dur.as_secs(),
                dur.subsec_millis(),
                r.level(),
                r.target(),
                r.args()
            );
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn migration_copies_missing_files_without_overwriting() {
        let dir = tempfile::tempdir().expect("tmp");
        let exe = dir.path().join("exe");
        let local = dir.path().join("local");
        let dst = dir.path().join("roaming");
        std::fs::create_dir_all(&exe).expect("mkdir");
        std::fs::create_dir_all(&local).expect("mkdir");
        std::fs::write(exe.join("app.ron"), b"old-ron").expect("write");
        std::fs::write(local.join("onyxview.log"), b"old-log").expect("write");
        let dst_ron = dst.join("data").join("app.ron");
        let dst_log = dst.join("onyxview.log");
        migrate_from(Some(&exe), Some(&local), &dst_ron, &dst_log);
        assert_eq!(std::fs::read(&dst_ron).expect("read"), b"old-ron");
        assert_eq!(std::fs::read(&dst_log).expect("read"), b"old-log");
        // Existing destination data is never overwritten.
        std::fs::write(&dst_ron, b"new-ron").expect("write");
        migrate_from(Some(&exe), Some(&local), &dst_ron, &dst_log);
        assert_eq!(std::fs::read(&dst_ron).expect("read"), b"new-ron");
    }
}

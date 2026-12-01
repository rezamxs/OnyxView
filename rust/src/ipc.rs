//! Single instance: the first OnyxView listens on a per-user local socket
//! (a named pipe on Windows); every later launch forwards its paths there and
//! exits. Explorer's multi-select "Open with" starts one process per file, so
//! the running instance merges a burst of them (`logic::LaunchBatcher`).

use std::ffi::OsString;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::mpsc::Sender;

use interprocess::local_socket::{GenericNamespaced, ListenerOptions, Name, Stream, prelude::*};

/// More than this is not a launch request: the peer is dropped.
const MAX_IPC_BYTES: u64 = 1 << 20;

/// The per-user socket name: a stable hash (FNV-1a) of the FULL user name,
/// so Persian or other non-ASCII user names get their own instance instead
/// of all sharing "OnyxViewSingleInstance-".
pub fn pipe_name(user: &str) -> String {
    let hash = user.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| {
        (h ^ b as u64).wrapping_mul(0x0100_0000_01b3)
    });
    format!("OnyxViewSingleInstance-{hash:016x}")
}

fn name() -> std::io::Result<Name<'static>> {
    let user = std::env::var_os("USERNAME")
        .or_else(|| std::env::var_os("USER"))
        .unwrap_or_default();
    pipe_name(&user.to_string_lossy()).to_ns_name::<GenericNamespaced>()
}

/// Paths on the wire, each ended by a NUL (never part of a path): UTF-16LE
/// on Windows, raw bytes elsewhere, so names that are not valid Unicode and
/// names with a newline arrive unchanged.
pub fn encode(paths: &[PathBuf]) -> Vec<u8> {
    let mut out = Vec::new();
    for p in paths {
        #[cfg(windows)]
        {
            use std::os::windows::ffi::OsStrExt;
            p.as_os_str()
                .encode_wide()
                .for_each(|u| out.extend(u.to_le_bytes()));
            out.extend([0, 0]);
        }
        #[cfg(not(windows))]
        {
            use std::os::unix::ffi::OsStrExt;
            out.extend(p.as_os_str().as_bytes());
            out.push(0);
        }
    }
    out
}

/// The inverse of `encode`; blank entries are dropped.
pub fn decode(buf: &[u8]) -> Vec<PathBuf> {
    #[cfg(windows)]
    let parts: Vec<OsString> = {
        use std::os::windows::ffi::OsStringExt;
        let wide: Vec<u16> = buf
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes(*c))
            .collect();
        wide.split(|&u| u == 0).map(OsString::from_wide).collect()
    };
    #[cfg(not(windows))]
    let parts: Vec<OsString> = {
        use std::os::unix::ffi::OsStrExt;
        buf.split(|&b| b == 0)
            .map(|s| std::ffi::OsStr::from_bytes(s).to_os_string())
            .collect()
    };
    parts
        .into_iter()
        .filter(|p| !p.to_string_lossy().trim().is_empty())
        .map(PathBuf::from)
        .collect()
}

/// True when a running instance accepted `paths` (an empty list only raises it).
pub fn forward(paths: &[PathBuf]) -> bool {
    let Ok(n) = name() else { return false };
    let Ok(mut s) = Stream::connect(n) else {
        return false;
    };
    if s.write_all(&encode(paths)).and_then(|_| s.flush()).is_err() {
        return false;
    }
    drop(s);
    // Only the foreground process may raise a window: hand that right over.
    #[cfg(windows)]
    // SAFETY: plain Win32 call without pointers
    unsafe {
        windows_sys::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(u32::MAX); // ASFW_ANY
    }
    true
}

/// Start listening. `None` when another instance already owns the name.
/// Each forwarded launch is sent as its list of paths; `wake` is called after.
pub fn listen(tx: Sender<Vec<PathBuf>>, wake: impl Fn() + Send + 'static) -> Option<()> {
    let listener = ListenerOptions::new()
        .name(name().ok()?)
        .create_sync()
        .ok()?;
    std::thread::Builder::new()
        .name("single-instance".into())
        .spawn(move || {
            for conn in listener.incoming() {
                let Ok(conn) = conn else { continue };
                let mut buf = Vec::new();
                if conn.take(MAX_IPC_BYTES + 1).read_to_end(&mut buf).is_err()
                    || buf.len() as u64 > MAX_IPC_BYTES
                {
                    log::warn!("dropped a forwarded launch that was unreadable or too large");
                    continue;
                }
                if tx.send(decode(&buf)).is_err() {
                    return; // the window is gone
                }
                wake();
            }
        })
        .ok()?;
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pipe_names_differ_per_user() {
        let (a, b) = (pipe_name("رضا"), pipe_name("علی"));
        assert_ne!(a, b);
        assert_ne!(a, pipe_name(""));
        assert_eq!(a, pipe_name("رضا"), "stable");
        assert!(a.is_ascii() && a.len() == "OnyxViewSingleInstance-".len() + 16);
    }

    #[test]
    fn paths_round_trip() {
        let paths: Vec<PathBuf> = ["C:\\فیلم\\قسمت ۲.mkv", "a\nb.mp4", "x.srt"]
            .map(PathBuf::from)
            .into();
        assert_eq!(decode(&encode(&paths)), paths);
        assert!(decode(&encode(&[])).is_empty());
        assert!(decode(&encode(&[PathBuf::from("  ")])).is_empty());
    }
}

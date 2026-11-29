//! Single instance: the first OnyxView listens on a per-user local socket
//! (a named pipe on Windows); every later launch forwards its paths there and
//! exits. Explorer's multi-select "Open with" starts one process per file, so
//! the running instance merges a burst of them (`logic::LaunchBatcher`).

use std::io::{Read, Write};
use std::sync::mpsc::Sender;

use interprocess::local_socket::{GenericNamespaced, ListenerOptions, Name, Stream, prelude::*};

/// More than this is not a launch request: the peer is dropped.
const MAX_IPC_BYTES: u64 = 1 << 20;

fn name() -> std::io::Result<Name<'static>> {
    let user = std::env::var("USERNAME")
        .or_else(|_| std::env::var("USER"))
        .unwrap_or_default();
    let safe: String = user.chars().filter(char::is_ascii_alphanumeric).collect();
    format!("OnyxViewSingleInstance-{safe}").to_ns_name::<GenericNamespaced>()
}

/// True when a running instance accepted `paths` (an empty list only raises it).
pub fn forward(paths: &[String]) -> bool {
    let Ok(n) = name() else { return false };
    let Ok(mut s) = Stream::connect(n) else {
        return false;
    };
    if s.write_all(paths.join("\n").as_bytes())
        .and_then(|_| s.flush())
        .is_err()
    {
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
pub fn listen(tx: Sender<Vec<String>>, wake: impl Fn() + Send + 'static) -> Option<()> {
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
                // split('\n'), never lines(): U+2028 and friends are legal in file names
                let text = String::from_utf8_lossy(&buf);
                let paths = text
                    .split('\n')
                    .filter(|p| !p.trim().is_empty())
                    .map(str::to_string)
                    .collect();
                if tx.send(paths).is_err() {
                    return; // the window is gone
                }
                wake();
            }
        })
        .ok()?;
    Some(())
}

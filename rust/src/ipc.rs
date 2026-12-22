//! Single instance: the first OnyxView listens on a per-user local socket
//! (a named pipe on Windows); every later launch forwards its paths there and
//! exits. Explorer's multi-select "Open with" starts one process per file, so
//! the running instance merges a burst of them (`logic::LaunchBatcher`).
//!
//! Security hardening:
//! - On Windows, the pipe name is hashed from the real process token user SID
//!   (not the spoofable `USERNAME` environment variable).
//! - The Windows named pipe uses a protected DACL granting access only to the
//!   current user SID.
//! - Accepted streams use bounded timeout reads (`PeekNamedPipe` on Windows
//!   instead of `PIPE_NOWAIT` with `ReadFileEx`, non-blocking reads elsewhere)
//!   so a hung client cannot block subsequent "Open with" launches.
//! - `AllowSetForegroundWindow` is called with the exact server PID (never
//!   `ASFW_ANY`).

use std::ffi::OsString;
use std::io::{self, ErrorKind, Read, Write};
use std::path::PathBuf;
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

use interprocess::local_socket::{
    GenericNamespaced, ListenerNonblockingMode, ListenerOptions, Name, Stream, prelude::*,
};

/// More than this is not a launch request: the peer is dropped.
const MAX_IPC_BYTES: u64 = 1 << 20;
/// Maximum time allowed for a connected client to send its payload and EOF.
const READ_TIMEOUT: Duration = Duration::from_secs(2);

/// The per-user socket name: a stable hash (FNV-1a) of the user identifier
/// (the real Windows user SID on Windows, or `USER` elsewhere).
pub fn pipe_name(user_id: &str) -> String {
    let hash = user_id.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| {
        (h ^ b as u64).wrapping_mul(0x0100_0000_01b3)
    });
    format!("OnyxViewSingleInstance-{hash:016x}")
}

/// Protected SDDL granting full access only to `sid`.
#[cfg(any(windows, test))]
fn user_sddl(sid: &str) -> String {
    format!("D:P(A;;GA;;;{sid})")
}

/// Real SID string (e.g. `S-1-5-21-...`) of the current Windows process token.
#[cfg(windows)]
fn current_user_sid() -> io::Result<String> {
    use windows_sys::Win32::Foundation::{CloseHandle, LocalFree};
    use windows_sys::Win32::Security::Authorization::ConvertSidToStringSidW;
    use windows_sys::Win32::Security::{GetTokenInformation, TOKEN_QUERY, TOKEN_USER, TokenUser};
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

    let mut token = std::ptr::null_mut();
    // SAFETY: queries the current process token handle; closed below
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) } == 0 {
        return Err(io::Error::last_os_error());
    }
    struct HandleGuard(windows_sys::Win32::Foundation::HANDLE);
    impl Drop for HandleGuard {
        fn drop(&mut self) {
            // SAFETY: valid token handle owned by this guard
            unsafe { CloseHandle(self.0) };
        }
    }
    let _guard = HandleGuard(token);

    let mut needed = 0u32;
    // SAFETY: probes required buffer size (returns FALSE with ERROR_INSUFFICIENT_BUFFER)
    unsafe { GetTokenInformation(token, TokenUser, std::ptr::null_mut(), 0, &mut needed) };
    if needed == 0 {
        return Err(io::Error::last_os_error());
    }
    let mut buf = vec![0u64; (needed as usize).div_ceil(8)];
    // SAFETY: `buf` is 8-byte aligned and holds at least `needed` bytes
    if unsafe {
        GetTokenInformation(
            token,
            TokenUser,
            buf.as_mut_ptr().cast(),
            needed,
            &mut needed,
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: `GetTokenInformation(TokenUser)` initializes a `TOKEN_USER` header in `buf`
    let user = unsafe { &*(buf.as_ptr().cast::<TOKEN_USER>()) };
    let mut sid_w: *mut u16 = std::ptr::null_mut();
    // SAFETY: converts valid SID into a LocalAlloc wide string freed with LocalFree
    if unsafe { ConvertSidToStringSidW(user.User.Sid, &mut sid_w) } == 0 || sid_w.is_null() {
        return Err(io::Error::last_os_error());
    }
    let mut len = 0usize;
    // SAFETY: `ConvertSidToStringSidW` returns a NUL-terminated UTF-16 string
    unsafe {
        while *sid_w.add(len) != 0 {
            len += 1;
        }
        let s = String::from_utf16_lossy(std::slice::from_raw_parts(sid_w, len));
        LocalFree(sid_w.cast());
        Ok(s)
    }
}

fn name() -> io::Result<(Name<'static>, Option<String>)> {
    #[cfg(windows)]
    {
        let sid = current_user_sid()?;
        let n = pipe_name(&sid).to_ns_name::<GenericNamespaced>()?;
        Ok((n, Some(sid)))
    }
    #[cfg(not(windows))]
    {
        let user = std::env::var_os("USER").unwrap_or_default();
        let n = pipe_name(&user.to_string_lossy()).to_ns_name::<GenericNamespaced>()?;
        Ok((n, None))
    }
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

/// Read until EOF, rejecting payloads larger than `max_bytes` or taking longer
/// than `timeout`. Works on non-blocking streams (`WouldBlock`).
#[cfg(any(not(windows), test))]
fn read_with_timeout(
    reader: &mut impl Read,
    max_bytes: u64,
    timeout: Duration,
) -> io::Result<Vec<u8>> {
    let deadline = Instant::now() + timeout;
    let mut out = Vec::new();
    let mut chunk = [0u8; 8192];
    loop {
        match reader.read(&mut chunk) {
            Ok(0) => return Ok(out),
            Ok(n) => {
                if (out.len() + n) as u64 > max_bytes {
                    return Err(io::Error::new(
                        ErrorKind::InvalidData,
                        "IPC payload too large",
                    ));
                }
                out.extend_from_slice(&chunk[..n]);
            }
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(e) if e.kind() == ErrorKind::WouldBlock => {
                if Instant::now() >= deadline {
                    return Err(io::Error::new(ErrorKind::TimedOut, "IPC read timed out"));
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            Err(e) => return Err(e),
        }
    }
}

/// Read from an accepted local socket with a byte cap and deadline.
/// On Windows, `interprocess` uses overlapped `ReadFileEx`, which fails with
/// `ERROR_NO_DATA` under `PIPE_NOWAIT`; poll `PeekNamedPipe` on a blocking pipe
/// instead and only call `read` when bytes are already buffered.
#[cfg(windows)]
fn read_stream_with_timeout(
    stream: &mut Stream,
    max_bytes: u64,
    timeout: Duration,
) -> io::Result<Vec<u8>> {
    use std::os::windows::io::{AsHandle, AsRawHandle};
    use windows_sys::Win32::Foundation::{ERROR_BROKEN_PIPE, ERROR_PIPE_NOT_CONNECTED};
    use windows_sys::Win32::System::Pipes::PeekNamedPipe;

    let Stream::NamedPipe(np) = stream;
    let raw = np.as_handle().as_raw_handle();
    let deadline = Instant::now() + timeout;
    let mut out = Vec::new();
    let mut chunk = [0u8; 8192];
    loop {
        let mut avail = 0u32;
        // SAFETY: `raw` is a live named-pipe handle owned by `stream`
        let ok = unsafe {
            PeekNamedPipe(
                raw,
                std::ptr::null_mut(),
                0,
                std::ptr::null_mut(),
                &mut avail,
                std::ptr::null_mut(),
            )
        };
        if ok == 0 {
            let err = io::Error::last_os_error();
            let code = err.raw_os_error().map(|c| c as u32);
            if matches!(code, Some(ERROR_BROKEN_PIPE | ERROR_PIPE_NOT_CONNECTED)) {
                return Ok(out);
            }
            return Err(err);
        }
        if avail == 0 {
            if Instant::now() >= deadline {
                return Err(io::Error::new(ErrorKind::TimedOut, "IPC read timed out"));
            }
            std::thread::sleep(Duration::from_millis(5));
            continue;
        }
        let want = (avail as usize).min(chunk.len());
        match stream.read(&mut chunk[..want]) {
            Ok(0) => return Ok(out),
            Ok(n) => {
                if (out.len() + n) as u64 > max_bytes {
                    return Err(io::Error::new(
                        ErrorKind::InvalidData,
                        "IPC payload too large",
                    ));
                }
                out.extend_from_slice(&chunk[..n]);
            }
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(e) if e.kind() == ErrorKind::BrokenPipe => return Ok(out),
            Err(e) => return Err(e),
        }
    }
}

#[cfg(not(windows))]
fn read_stream_with_timeout(
    stream: &mut Stream,
    max_bytes: u64,
    timeout: Duration,
) -> io::Result<Vec<u8>> {
    read_with_timeout(stream, max_bytes, timeout)
}

/// True when a running instance accepted `paths` (an empty list only raises it).
pub fn forward(paths: &[PathBuf]) -> bool {
    let t0 = Instant::now();
    let Ok((n, _)) = name() else { return false };
    let Ok(mut s) = Stream::connect(n) else {
        return false;
    };
    #[cfg(windows)]
    let server_pid = s.peer_creds().ok().and_then(|c| c.pid());
    if s.write_all(&encode(paths)).and_then(|_| s.flush()).is_err() {
        return false;
    }
    drop(s);
    // Grant foreground activation only to the running OnyxView PID (never ASFW_ANY).
    #[cfg(windows)]
    if let Some(pid) = server_pid {
        // SAFETY: plain Win32 call taking a process ID
        unsafe {
            windows_sys::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(pid);
        }
    }
    log::debug!(
        "ipc::forward handed off {} path(s) in {} ms",
        paths.len(),
        t0.elapsed().as_millis()
    );
    true
}

fn create_listener(
    n: Name<'static>,
    _sid: Option<&str>,
) -> io::Result<interprocess::local_socket::Listener> {
    let mode = if cfg!(windows) {
        ListenerNonblockingMode::Neither
    } else {
        ListenerNonblockingMode::Stream
    };
    let opts = ListenerOptions::new().name(n).nonblocking(mode);
    #[cfg(windows)]
    let opts = {
        use interprocess::os::windows::local_socket::ListenerOptionsExt;
        use interprocess::os::windows::security_descriptor::SecurityDescriptor;
        let sid =
            _sid.ok_or_else(|| io::Error::new(ErrorKind::PermissionDenied, "missing user SID"))?;
        let sddl = widestring::U16CString::from_str(user_sddl(sid))
            .map_err(|e| io::Error::new(ErrorKind::InvalidInput, e))?;
        let sd = SecurityDescriptor::deserialize(&sddl)?;
        opts.security_descriptor(sd)
    };
    opts.create_sync()
}

/// Start listening. `None` when another instance already owns the name.
/// Each forwarded launch is sent as its list of paths; `wake` is called after.
pub fn listen(tx: Sender<Vec<PathBuf>>, wake: impl Fn() + Send + 'static) -> Option<()> {
    let (n, sid) = name().ok()?;
    let listener = create_listener(n, sid.as_deref()).ok()?;
    std::thread::Builder::new()
        .name("single-instance".into())
        .spawn(move || {
            for conn in listener.incoming() {
                let Ok(mut conn) = conn else { continue };
                match read_stream_with_timeout(&mut conn, MAX_IPC_BYTES, READ_TIMEOUT) {
                    Ok(buf) => {
                        if tx.send(decode(&buf)).is_err() {
                            return; // the window is gone
                        }
                        wake();
                    }
                    Err(e) => {
                        log::warn!("dropped a forwarded launch: {e}");
                    }
                }
            }
        })
        .ok()?;
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    struct HungReader;
    impl Read for HungReader {
        fn read(&mut self, _buf: &mut [u8]) -> io::Result<usize> {
            Err(io::Error::from(ErrorKind::WouldBlock))
        }
    }

    #[test]
    fn pipe_names_differ_per_user() {
        let (a, b) = (pipe_name("S-1-5-21-1000"), pipe_name("S-1-5-21-1001"));
        assert_ne!(a, b);
        assert_ne!(a, pipe_name(""));
        assert_eq!(a, pipe_name("S-1-5-21-1000"), "stable");
        assert!(a.is_ascii() && a.len() == "OnyxViewSingleInstance-".len() + 16);
        assert_eq!(user_sddl("S-1-5-21-1000"), "D:P(A;;GA;;;S-1-5-21-1000)");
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

    #[test]
    fn hung_reader_times_out_and_oversized_payload_is_rejected() {
        let err = read_with_timeout(&mut HungReader, 1024, Duration::from_millis(40))
            .expect_err("hung client must time out");
        assert_eq!(err.kind(), ErrorKind::TimedOut);
        let big = vec![b'a'; 2048];
        let err = read_with_timeout(&mut big.as_slice(), 1024, Duration::from_secs(1))
            .expect_err("oversized payload must fail");
        assert_eq!(err.kind(), ErrorKind::InvalidData);
    }

    #[cfg(windows)]
    #[test]
    fn real_sid_and_secured_pipe_work_with_hung_client_timeout() {
        let sid = current_user_sid().expect("current_user_sid");
        assert!(sid.starts_with("S-1-"), "{sid}");
        let sock = format!(
            "OnyxViewTest-{}-{:x}",
            std::process::id(),
            Instant::now().elapsed().as_nanos()
        );
        let n1 = sock
            .clone()
            .to_ns_name::<GenericNamespaced>()
            .expect("name");
        let n2 = sock.to_ns_name::<GenericNamespaced>().expect("name");
        let listener = create_listener(n1, Some(&sid)).expect("secured listener");
        let (tx, rx) = std::sync::mpsc::channel();
        let handle = std::thread::spawn(move || {
            for conn in listener.incoming().take(2) {
                if let Ok(mut conn) = conn
                    && let Ok(buf) = read_stream_with_timeout(
                        &mut conn,
                        MAX_IPC_BYTES,
                        Duration::from_millis(150),
                    )
                {
                    let _ = tx.send(decode(&buf));
                }
            }
        });
        // Client 1 hangs without writing or closing.
        let hung = Stream::connect(n2.clone()).expect("client 1");
        std::thread::sleep(Duration::from_millis(250));
        // Client 2 must still be served after client 1 times out.
        let mut ok_client = Stream::connect(n2).expect("client 2");
        assert!(ok_client.peer_creds().ok().and_then(|c| c.pid()).is_some());
        ok_client
            .write_all(&encode(&[PathBuf::from("ok.mp4")]))
            .expect("write");
        ok_client.flush().expect("flush");
        drop(ok_client);
        let got = rx
            .recv_timeout(Duration::from_secs(2))
            .expect("client 2 received");
        assert_eq!(got, vec![PathBuf::from("ok.mp4")]);
        drop(hung);
        let _ = handle.join();
    }
}

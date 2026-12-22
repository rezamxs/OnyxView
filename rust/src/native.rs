//! The native video window: libVLC draws the picture itself (Direct3D, on
//! its own thread) into a child window of the app's main window, as the
//! Python app did with `set_hwnd` — no frame ever passes through the app.
//!
//! Two plain Win32 child windows of the eframe/winit window:
//!
//! * the **host** covers the part of the media area the picture may use
//!   (the "frame" of `aspect::video_geometry`) and clips everything inside
//!   it;
//! * the **video** window inside it covers the WHOLE picture (larger than
//!   the host when Fill/Crop cut the picture) and is handed to
//!   `libvlc_media_player_set_hwnd`.
//!
//! Both are disabled (`WS_DISABLED`) and answer `WM_NCHITTEST` with
//! `HTTRANSPARENT`, and libVLC's own windows are disabled too (mouse and key
//! input off): clicks, double clicks, the wheel, drag and drop and the
//! keyboard all reach the main window, exactly as over a photo.
//!
//! **Airspace.** A native child window covers whatever egui draws under it.
//! Every egui layer above the page (the glass bar, toast, info chip, menus,
//! tooltips, dialogs) is cut out of the host with a window region
//! (`SetWindowRgn`, rounded like the panel), so egui's drawing shows through
//! the hole while the rest of the picture stays native. One window, one
//! input path, no second top-level window to keep in step.

/// A rectangle in physical pixels, (x, y, width, height).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct IRect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl IRect {
    /// egui points -> physical pixels (outward rounding: no 1 px seams).
    pub fn from_points(min: (f32, f32), max: (f32, f32), ppp: f32) -> Self {
        let (x0, y0) = ((min.0 * ppp).floor() as i32, (min.1 * ppp).floor() as i32);
        let (x1, y1) = ((max.0 * ppp).ceil() as i32, (max.1 * ppp).ceil() as i32);
        Self {
            x: x0,
            y: y0,
            w: (x1 - x0).max(0),
            h: (y1 - y0).max(0),
        }
    }
    pub fn intersects(&self, o: &IRect) -> bool {
        self.x < o.x + o.w && o.x < self.x + self.w && self.y < o.y + o.h && o.y < self.y + self.h
    }
    pub fn offset(&self, dx: i32, dy: i32) -> Self {
        Self {
            x: self.x + dx,
            y: self.y + dy,
            ..*self
        }
    }
}

/// True when `SetWindowRgn` must be rebuilt: either the host rectangle changed
/// size (so the old region would clip newly exposed video) or the hole list
/// changed in host-relative coordinates.
pub fn should_update_region(resized: bool, old: &[Hole], new: &[Hole]) -> bool {
    resized || old != new
}

/// A part of the host cut out for egui (a panel, menu or tooltip), in the
/// main window's client pixels, with its corner radius in pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hole {
    pub rect: IRect,
    pub radius: i32,
}

/// The whole picture's rectangle for a destination `d` that shows the `uv`
/// part of it (Fill/Crop show a part; the rest lies outside `d`).
pub fn picture_rect(d: (f32, f32, f32, f32), uv: (f32, f32, f32, f32)) -> (f32, f32, f32, f32) {
    let (uw, vh) = ((uv.2 - uv.0).max(1e-6), (uv.3 - uv.1).max(1e-6));
    let (w, h) = (d.2 / uw, d.3 / vh);
    (d.0 - uv.0 * w, d.1 - uv.1 * h, w, h)
}

/// One window as Windows sees it (GUI smoke report: where libVLC's own
/// video window ended up).
#[derive(Clone, Debug, serde::Serialize)]
pub struct WinInfo {
    pub class: String,
    pub title: String,
    pub visible: bool,
    /// on the screen
    pub rect: (i32, i32, i32, i32),
}

/// GUI smoke run: may the screen be captured now? While a video plays, not
/// before libVLC has put its first picture of the CURRENT file on the
/// screen (`first_picture_at`, UI clock) and the window has had `settle_s`
/// to compose it: right after a playlist switch the old picture is gone
/// and the new one not drawn yet, which would capture a black window. Gives
/// up at `give_up_at` (a file that never shows a picture is then reported
/// as it is, and CI fails on it).
pub fn smoke_capture_ready(
    video: bool,
    first_picture_at: Option<f64>,
    now: f64,
    give_up_at: f64,
) -> bool {
    const SETTLE_S: f64 = 0.4;
    !video || now >= give_up_at || first_picture_at.is_some_and(|t| now - t >= SETTLE_S)
}

#[cfg(windows)]
pub use win::{
    HeadlessWindow, VideoHost, capture_screen, process_windows, window_rect, window_tree,
};

/// Not on Windows (local `cargo check` only): no native video window, the
/// app falls back to drawing frames itself.
#[cfg(not(windows))]
mod stub {
    use super::{Hole, IRect};
    pub struct VideoHost;
    impl VideoHost {
        pub fn new(_parent: isize) -> Result<Self, String> {
            Err("native video needs Windows".into())
        }
        pub fn hwnd(&self) -> isize {
            0
        }
        pub fn place(&mut self, _frame: IRect, _picture: IRect, _holes: &[Hole]) {}
        pub fn hide(&mut self) {}
        pub fn shown(&self) -> bool {
            false
        }
        pub fn screen_rect(&self) -> Option<IRect> {
            None
        }
    }
    pub struct HeadlessWindow;
    impl HeadlessWindow {
        pub fn new(_w: i32, _h: i32) -> Result<Self, String> {
            Err("native video needs Windows".into())
        }
        pub fn hwnd(&self) -> isize {
            0
        }
    }
    pub fn capture_screen(_r: IRect) -> Option<image::RgbaImage> {
        None
    }
    pub fn window_rect(_hwnd: isize) -> Option<IRect> {
        None
    }
    pub fn window_tree(_root: isize) -> Vec<super::WinInfo> {
        Vec::new()
    }
    pub fn process_windows() -> Vec<super::WinInfo> {
        Vec::new()
    }
}
#[cfg(not(windows))]
pub use stub::{
    HeadlessWindow, VideoHost, capture_screen, process_windows, window_rect, window_tree,
};

#[cfg(windows)]
mod win {
    use super::{Hole, IRect};
    use std::sync::OnceLock;
    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
    use windows_sys::Win32::Graphics::Gdi::{
        BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLACK_BRUSH, BitBlt, CombineRgn,
        CreateCompatibleBitmap, CreateCompatibleDC, CreateRectRgn, CreateRoundRectRgn,
        DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, GetDIBits, GetStockObject, RGN_DIFF,
        ReleaseDC, SRCCOPY, SelectObject, SetWindowRgn,
    };
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::System::Threading::GetCurrentProcessId;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::EnableWindow;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, EnumChildWindows,
        EnumWindows, GetClassNameW, GetMessageW, GetWindowRect, GetWindowThreadProcessId,
        HTTRANSPARENT, InternalGetWindowText, IsWindowVisible, MSG, PostThreadMessageW,
        RegisterClassExW, SW_HIDE, SW_SHOWNA, SWP_NOACTIVATE, SWP_NOZORDER, SetWindowPos,
        ShowWindow, TranslateMessage, WM_NCHITTEST, WM_QUIT, WNDCLASSEXW, WS_CHILD,
        WS_CLIPCHILDREN, WS_CLIPSIBLINGS, WS_DISABLED, WS_EX_NOACTIVATE, WS_EX_NOPARENTNOTIFY,
        WS_OVERLAPPEDWINDOW, WS_VISIBLE,
    };

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain([0]).collect()
    }

    /// Never a target for the mouse: hit tests fall through to the main window.
    unsafe extern "system" fn wndproc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        if msg == WM_NCHITTEST {
            return HTTRANSPARENT as LRESULT;
        }
        // SAFETY: the arguments come straight from the system
        unsafe { DefWindowProcW(h, msg, wp, lp) }
    }

    /// The window class of both child windows: black background, no cursor
    /// of its own, transparent to hit tests.
    fn class() -> &'static [u16] {
        static CLASS: OnceLock<Vec<u16>> = OnceLock::new();
        CLASS.get_or_init(|| {
            let name = wide("OnyxViewVideo");
            // SAFETY: a plain class registration; the name outlives the process (static)
            unsafe {
                let wc = WNDCLASSEXW {
                    cbSize: size_of::<WNDCLASSEXW>() as u32,
                    style: 0,
                    lpfnWndProc: Some(wndproc),
                    cbClsExtra: 0,
                    cbWndExtra: 0,
                    hInstance: GetModuleHandleW(std::ptr::null()),
                    hIcon: std::ptr::null_mut(),
                    hCursor: std::ptr::null_mut(),
                    hbrBackground: GetStockObject(BLACK_BRUSH),
                    lpszMenuName: std::ptr::null(),
                    lpszClassName: name.as_ptr(),
                    hIconSm: std::ptr::null_mut(),
                };
                if RegisterClassExW(&wc) == 0 {
                    log::warn!("video window class not registered");
                }
            }
            name
        })
    }

    fn child(parent: HWND) -> Result<HWND, String> {
        // SAFETY: a child of a live window, created on the caller's (UI) thread
        let h = unsafe {
            CreateWindowExW(
                WS_EX_NOPARENTNOTIFY | WS_EX_NOACTIVATE,
                class().as_ptr(),
                std::ptr::null(),
                WS_CHILD | WS_CLIPCHILDREN | WS_CLIPSIBLINGS | WS_DISABLED,
                0,
                0,
                16,
                16,
                parent,
                std::ptr::null_mut(),
                GetModuleHandleW(std::ptr::null()),
                std::ptr::null(),
            )
        };
        if h.is_null() {
            return Err(format!(
                "video window not created ({})",
                std::io::Error::last_os_error()
            ));
        }
        // SAFETY: our own window; disabled = never takes focus or input
        unsafe { EnableWindow(h, 0) };
        Ok(h)
    }

    /// The host + video child windows (see the module docs). Create, move
    /// and drop it on the UI thread that owns the main window.
    pub struct VideoHost {
        host: HWND,
        video: HWND,
        shown: bool,
        host_at: IRect,
        video_at: IRect,
        holes: Vec<Hole>,
    }

    impl VideoHost {
        /// `parent`: the main window (its HWND).
        pub fn new(parent: isize) -> Result<Self, String> {
            let host = child(parent as HWND)?;
            let video = match child(host) {
                Ok(v) => v,
                Err(e) => {
                    // SAFETY: created above, destroyed once
                    unsafe { DestroyWindow(host) };
                    return Err(e);
                }
            };
            // SAFETY: our own child; visible inside the (still hidden) host
            unsafe { ShowWindow(video, SW_SHOWNA) };
            Ok(Self {
                host,
                video,
                shown: false,
                host_at: IRect::default(),
                video_at: IRect::default(),
                holes: Vec::new(),
            })
        }

        /// The window libVLC draws into.
        pub fn hwnd(&self) -> isize {
            self.video as isize
        }

        /// Show the picture: `frame` (where it may appear) and `picture`
        /// (the whole picture, may be larger) in the main window's client
        /// pixels; `holes` are cut out of it for egui. Only what changed is
        /// sent to Windows.
        pub fn place(&mut self, frame: IRect, picture: IRect, holes: &[Hole]) {
            let inner = picture.offset(-frame.x, -frame.y);
            // holes in the host's own coordinates, only those that touch it
            let local: Vec<Hole> = holes
                .iter()
                .filter(|h| h.rect.intersects(&frame))
                .map(|h| Hole {
                    rect: h.rect.offset(-frame.x, -frame.y),
                    radius: h.radius,
                })
                .collect();
            let flags = SWP_NOZORDER | SWP_NOACTIVATE;
            let resized = frame.w != self.host_at.w || frame.h != self.host_at.h;
            // SAFETY: our own windows, on their thread
            unsafe {
                if frame != self.host_at {
                    SetWindowPos(
                        self.host,
                        std::ptr::null_mut(),
                        frame.x,
                        frame.y,
                        frame.w.max(1),
                        frame.h.max(1),
                        flags,
                    );
                    self.host_at = frame;
                }
                if inner != self.video_at {
                    SetWindowPos(
                        self.video,
                        std::ptr::null_mut(),
                        inner.x,
                        inner.y,
                        inner.w.max(1),
                        inner.h.max(1),
                        flags,
                    );
                    self.video_at = inner;
                }
                if super::should_update_region(resized, &self.holes, &local) {
                    self.set_region(&local);
                    self.holes = local;
                }
                if !self.shown {
                    ShowWindow(self.host, SW_SHOWNA);
                    self.shown = true;
                }
            }
        }

        /// The host minus the holes (none: no region at all).
        unsafe fn set_region(&self, holes: &[Hole]) {
            // SAFETY: GDI regions we create; SetWindowRgn takes ownership of `rgn`
            unsafe {
                if holes.is_empty() {
                    SetWindowRgn(self.host, std::ptr::null_mut(), 1);
                    return;
                }
                let rgn = CreateRectRgn(0, 0, self.host_at.w.max(1), self.host_at.h.max(1));
                for h in holes {
                    let r = h.rect;
                    let d = (2 * h.radius).max(0);
                    let cut = if d > 0 {
                        CreateRoundRectRgn(r.x, r.y, r.x + r.w + 1, r.y + r.h + 1, d, d)
                    } else {
                        CreateRectRgn(r.x, r.y, r.x + r.w, r.y + r.h)
                    };
                    CombineRgn(rgn, rgn, cut, RGN_DIFF);
                    DeleteObject(cut);
                }
                if SetWindowRgn(self.host, rgn, 1) == 0 {
                    DeleteObject(rgn);
                }
            }
        }

        /// Hide the picture (photos, audio, welcome page).
        pub fn hide(&mut self) {
            if self.shown {
                // SAFETY: our own window
                unsafe { ShowWindow(self.host, SW_HIDE) };
                self.shown = false;
            }
        }

        pub fn shown(&self) -> bool {
            self.shown
        }

        /// The host's rectangle on the screen (CI screen capture).
        pub fn screen_rect(&self) -> Option<IRect> {
            window_rect(self.host as isize)
        }
    }

    /// A window's rectangle on the screen.
    pub fn window_rect(hwnd: isize) -> Option<IRect> {
        let mut r = RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        // SAFETY: GetWindowRect fails cleanly on a stale handle; valid out-pointer
        (unsafe { GetWindowRect(hwnd as HWND, &mut r) } != 0).then_some(IRect {
            x: r.left,
            y: r.top,
            w: r.right - r.left,
            h: r.bottom - r.top,
        })
    }

    /// Never sends a message: GetWindowText would send WM_GETTEXT to
    /// libVLC's window thread, which may itself be waiting on ours.
    fn info(h: HWND) -> super::WinInfo {
        let mut buf = [0u16; 256];
        // SAFETY: valid buffers of the given length; a stale handle just yields 0
        let (class, title, visible) = unsafe {
            let n = GetClassNameW(h, buf.as_mut_ptr(), buf.len() as i32).max(0) as usize;
            let class = String::from_utf16_lossy(&buf[..n]);
            let n = InternalGetWindowText(h, buf.as_mut_ptr(), buf.len() as i32).max(0) as usize;
            (
                class,
                String::from_utf16_lossy(&buf[..n]),
                IsWindowVisible(h) != 0,
            )
        };
        let r = window_rect(h as isize).unwrap_or_default();
        super::WinInfo {
            class,
            title,
            visible,
            rect: (r.x, r.y, r.w, r.h),
        }
    }

    unsafe extern "system" fn collect(h: HWND, lp: LPARAM) -> i32 {
        // SAFETY: `lp` is the &mut Vec<HWND> passed by the enumerating caller
        unsafe { (*(lp as *mut Vec<HWND>)).push(h) };
        1
    }

    /// Every window below `root` (libVLC's own video windows live inside ours).
    pub fn window_tree(root: isize) -> Vec<super::WinInfo> {
        let mut found: Vec<HWND> = Vec::new();
        // SAFETY: the callback only pushes into `found`, alive for the call
        unsafe { EnumChildWindows(root as HWND, Some(collect), &mut found as *mut _ as LPARAM) };
        found.into_iter().map(info).collect()
    }

    /// The top-level windows of this process (a stray libVLC window shows up here).
    pub fn process_windows() -> Vec<super::WinInfo> {
        let mut found: Vec<HWND> = Vec::new();
        // SAFETY: as above
        unsafe { EnumWindows(Some(collect), &mut found as *mut _ as LPARAM) };
        // SAFETY: plain queries
        let me = unsafe { GetCurrentProcessId() };
        found
            .into_iter()
            .filter(|&h| {
                let mut pid = 0u32;
                // SAFETY: valid out-pointer
                unsafe { GetWindowThreadProcessId(h, &mut pid) };
                pid == me
            })
            .map(info)
            .collect()
    }

    impl Drop for VideoHost {
        fn drop(&mut self) {
            // SAFETY: our own windows, destroyed once (the video window with its host)
            unsafe { DestroyWindow(self.host) };
        }
    }

    /// The screen's pixels in `r` (RGBA), as composed by Windows: what the
    /// user sees, libVLC's Direct3D picture included (CI screenshot).
    pub fn capture_screen(r: IRect) -> Option<image::RgbaImage> {
        if r.w <= 0 || r.h <= 0 {
            return None;
        }
        // SAFETY: GDI objects created, used and released here
        unsafe {
            let screen = GetDC(std::ptr::null_mut());
            if screen.is_null() {
                return None;
            }
            let dc = CreateCompatibleDC(screen);
            let bmp = CreateCompatibleBitmap(screen, r.w, r.h);
            let old = SelectObject(dc, bmp);
            let ok = BitBlt(dc, 0, 0, r.w, r.h, screen, r.x, r.y, SRCCOPY) != 0;
            SelectObject(dc, old);
            let mut info: BITMAPINFO = std::mem::zeroed();
            info.bmiHeader = BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: r.w,
                biHeight: -r.h, // top-down
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                ..std::mem::zeroed()
            };
            let mut px = vec![0u8; (r.w * r.h * 4) as usize];
            let lines = GetDIBits(
                dc,
                bmp,
                0,
                r.h as u32,
                px.as_mut_ptr().cast(),
                &mut info,
                DIB_RGB_COLORS,
            );
            DeleteObject(bmp);
            DeleteDC(dc);
            ReleaseDC(std::ptr::null_mut(), screen);
            if !ok || lines != r.h {
                return None;
            }
            for p in px.as_chunks_mut::<4>().0 {
                p.swap(0, 2); // BGRA -> RGBA
                p[3] = 255;
            }
            image::RgbaImage::from_raw(r.w as u32, r.h as u32, px)
        }
    }

    /// A visible top-level window with a video child, run by its own thread
    /// that does nothing but pump messages (the headless self-test plays
    /// through libVLC's native output into it).
    pub struct HeadlessWindow {
        thread: Option<std::thread::JoinHandle<()>>,
        thread_id: u32,
        video: isize,
    }

    impl HeadlessWindow {
        /// A `w` x `h` client area at the top left of the screen.
        pub fn new(w: i32, h: i32) -> Result<Self, String> {
            let (tx, rx) = std::sync::mpsc::channel();
            let thread = std::thread::spawn(move || {
                // SAFETY: windows of this thread, pumped by it until WM_QUIT
                unsafe {
                    let title = wide("OnyxView self-test");
                    let top = CreateWindowExW(
                        0,
                        class().as_ptr(),
                        title.as_ptr(),
                        WS_OVERLAPPEDWINDOW | WS_VISIBLE | WS_CLIPCHILDREN,
                        0,
                        0,
                        w + 16,
                        h + 39,
                        std::ptr::null_mut(),
                        std::ptr::null_mut(),
                        GetModuleHandleW(std::ptr::null()),
                        std::ptr::null(),
                    );
                    let video = if top.is_null() {
                        Err(format!(
                            "self-test window not created ({})",
                            std::io::Error::last_os_error()
                        ))
                    } else {
                        child(top).inspect(|&v| {
                            SetWindowPos(v, std::ptr::null_mut(), 0, 0, w, h, SWP_NOZORDER);
                            ShowWindow(v, SW_SHOWNA);
                        })
                    };
                    let _ = tx.send((
                        windows_sys::Win32::System::Threading::GetCurrentThreadId(),
                        video.map(|v| v as isize),
                    ));
                    let mut msg: MSG = std::mem::zeroed();
                    while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
                        TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                    }
                    if !top.is_null() {
                        DestroyWindow(top);
                    }
                }
            });
            let (thread_id, video) = rx
                .recv()
                .map_err(|_| "self-test window thread died".to_string())?;
            let quit = |id| {
                // SAFETY: posting to a thread with a message queue
                unsafe { PostThreadMessageW(id, WM_QUIT, 0, 0) };
            };
            match video {
                Ok(video) => Ok(Self {
                    thread: Some(thread),
                    thread_id,
                    video,
                }),
                Err(e) => {
                    quit(thread_id);
                    let _ = thread.join();
                    Err(e)
                }
            }
        }

        /// The window libVLC draws into.
        pub fn hwnd(&self) -> isize {
            self.video
        }
    }

    impl Drop for HeadlessWindow {
        fn drop(&mut self) {
            // SAFETY: the pump thread's queue exists until it returns
            unsafe { PostThreadMessageW(self.thread_id, WM_QUIT, 0, 0) };
            if let Some(t) = self.thread.take() {
                let _ = t.join();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn smoke_capture_waits_for_the_current_files_picture() {
        // photos, audio, welcome: at once
        assert!(smoke_capture_ready(false, None, 8.0, 12.0));
        // a video that was just switched to: no picture yet -> wait
        assert!(!smoke_capture_ready(true, None, 8.0, 12.0));
        // first picture shown, not composed yet -> wait; then capture
        assert!(!smoke_capture_ready(true, Some(7.9), 8.0, 12.0));
        assert!(smoke_capture_ready(true, Some(7.5), 8.0, 12.0));
        // never a picture: give up and report what is there
        assert!(smoke_capture_ready(true, None, 12.0, 12.0));
    }

    #[test]
    fn points_to_pixels_round_outward() {
        let r = IRect::from_points((10.2, 20.0), (110.6, 70.5), 1.25);
        assert_eq!(
            r,
            IRect {
                x: 12,
                y: 25,
                w: 127,
                h: 64
            }
        );
        assert!(r.intersects(&IRect {
            x: 138,
            y: 88,
            w: 5,
            h: 5
        }));
        assert!(!r.intersects(&IRect {
            x: 139,
            y: 25,
            w: 5,
            h: 5
        }));
    }

    #[test]
    fn fill_extends_the_picture_beyond_the_frame() {
        // a 4:3 film filling a 1600x900 area: the area shows the middle 75 %
        let area = (0.0, 0.0, 1600.0, 900.0);
        let (d, uv) = crate::aspect::video_geometry(area, 640.0, 480.0, &Default::default(), true);
        let p = picture_rect(d, uv);
        assert!(
            (p.0 - 0.0).abs() < 0.01 && (p.2 - 1600.0).abs() < 0.01,
            "{p:?}"
        );
        assert!(
            (p.1 + 150.0).abs() < 0.01 && (p.3 - 1200.0).abs() < 0.01,
            "{p:?}"
        );
        // fitted: the picture is the frame
        let (d, uv) = crate::aspect::video_geometry(area, 640.0, 480.0, &Default::default(), false);
        assert_eq!(picture_rect(d, uv), d);
    }

    #[test]
    fn region_rebuilds_when_host_resizes_even_with_identical_holes() {
        let hole = Hole {
            rect: IRect {
                x: 12,
                y: 16,
                w: 140,
                h: 32,
            },
            radius: 14,
        };
        assert!(!should_update_region(false, &[hole], &[hole]));
        assert!(should_update_region(true, &[hole], &[hole]));
        assert!(should_update_region(false, &[hole], &[]));
    }
}

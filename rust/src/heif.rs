//! HEIC/HEIF and AVIF decoding through libheif + libde265 (LGPL-3.0+) and
//! dav1d (BSD-2-Clause), loaded at run time from the app folder with
//! `libloading` — the same pattern as `vlc.rs`, so missing DLLs only disable
//! HEIC/AVIF with a clear message instead of stopping the app.

use std::ffi::{CStr, c_char, c_int, c_void};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use image::RgbaImage;
use libloading::Library;

const HEIF_ERROR_OK: c_int = 0;
const HEIF_COLORSPACE_RGB: c_int = 1;
const HEIF_CHROMA_INTERLEAVED_RGBA: c_int = 11;
const HEIF_CHANNEL_INTERLEAVED: c_int = 10;

/// User-facing message when the runtime HEIF/AVIF DLLs are absent.
pub const MISSING_MSG: &str = "HEIC/AVIF not supported (libheif.dll / libde265.dll missing)";

#[repr(C)]
struct HeifError {
    code: c_int,
    suberror: c_int,
    message: *const c_char,
}

impl HeifError {
    fn into_result(self, fallback: &str) -> Result<(), String> {
        if self.code == HEIF_ERROR_OK {
            return Ok(());
        }
        let msg = if self.message.is_null() {
            fallback.to_string()
        } else {
            // SAFETY: libheif returns a valid static/thread-owned NUL-terminated string
            unsafe { CStr::from_ptr(self.message) }
                .to_string_lossy()
                .into_owned()
        };
        Err(msg)
    }
}

struct Fns {
    init: Option<unsafe extern "C" fn(*const c_void) -> HeifError>,
    context_alloc: unsafe extern "C" fn() -> *mut c_void,
    context_free: unsafe extern "C" fn(*mut c_void),
    context_set_max_size: unsafe extern "C" fn(*mut c_void, c_int),
    context_read_mem:
        unsafe extern "C" fn(*mut c_void, *const c_void, usize, *const c_void) -> HeifError,
    context_primary_handle: unsafe extern "C" fn(*mut c_void, *mut *mut c_void) -> HeifError,
    handle_release: unsafe extern "C" fn(*const c_void),
    decode_image: unsafe extern "C" fn(
        *const c_void,
        *mut *mut c_void,
        c_int,
        c_int,
        *const c_void,
    ) -> HeifError,
    image_get_width: unsafe extern "C" fn(*const c_void, c_int) -> c_int,
    image_get_height: unsafe extern "C" fn(*const c_void, c_int) -> c_int,
    image_get_plane_ro2: unsafe extern "C" fn(*const c_void, c_int, *mut usize) -> *const u8,
    image_release: unsafe extern "C" fn(*const c_void),
}

struct HeifLib {
    f: Fns,
    // Keep dependency and main DLL handles alive for the process lifetime.
    // Note: intentionally not calling `heif_deinit()` from a static destructor,
    // as libheif forbids calling it after `exit()`.
    _deps: Vec<Library>,
    _lib: Library,
}

// SAFETY: libheif decoding uses a fresh `heif_context` per call; the loaded
// function pointers are immutable and safe to share across worker threads.
unsafe impl Send for HeifLib {}
unsafe impl Sync for HeifLib {}

fn app_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
        .unwrap_or_default()
}

fn load_from(dir: &Path) -> Result<HeifLib, String> {
    let mut deps = Vec::new();
    let (dep_names, main_names): (&[&str], &[&str]) = if cfg!(windows) {
        (
            &["libde265.dll", "dav1d.dll", "libdav1d-7.dll"],
            &["heif.dll", "libheif.dll"],
        )
    } else {
        (&[], &["libheif.so.1", "libheif.so"])
    };
    for name in dep_names {
        let p = dir.join(name);
        if p.is_file() {
            // SAFETY: loads an optional companion decoder DLL from the app folder
            if let Ok(lib) = unsafe { Library::new(&p) } {
                deps.push(lib);
            }
        }
    }
    let mut lib = None;
    for name in main_names {
        let candidate = if cfg!(windows) {
            dir.join(name)
        } else {
            PathBuf::from(name)
        };
        if cfg!(windows) && !candidate.is_file() {
            continue;
        }
        // SAFETY: loads libheif from the app folder (or system loader off Windows)
        match unsafe { Library::new(&candidate) } {
            Ok(l) => {
                lib = Some(l);
                break;
            }
            Err(e) => log::debug!("could not load {}: {e}", candidate.display()),
        }
    }
    let lib = lib.ok_or_else(|| MISSING_MSG.to_string())?;
    macro_rules! sym {
        ($name:literal) => {
            // SAFETY: signature matches libheif 1.23.x public C headers
            *unsafe { lib.get(concat!($name, "\0").as_bytes()) }
                .map_err(|e| format!("libheif lacks {}: {e}", $name))?
        };
    }
    let init =
        // SAFETY: optional symbol matching `heif_error heif_init(heif_init_params*)`
        unsafe { lib.get(b"heif_init\0") }.ok().map(|s| *s);
    let f = Fns {
        init,
        context_alloc: sym!("heif_context_alloc"),
        context_free: sym!("heif_context_free"),
        context_set_max_size: sym!("heif_context_set_maximum_image_size_limit"),
        context_read_mem: sym!("heif_context_read_from_memory_without_copy"),
        context_primary_handle: sym!("heif_context_get_primary_image_handle"),
        handle_release: sym!("heif_image_handle_release"),
        decode_image: sym!("heif_decode_image"),
        image_get_width: sym!("heif_image_get_width"),
        image_get_height: sym!("heif_image_get_height"),
        image_get_plane_ro2: sym!("heif_image_get_plane_readonly2"),
        image_release: sym!("heif_image_release"),
    };
    if let Some(heif_init) = f.init {
        // SAFETY: null params requests default built-in decoders
        unsafe { heif_init(std::ptr::null()) }.into_result("libheif init failed")?;
    }
    Ok(HeifLib {
        f,
        _deps: deps,
        _lib: lib,
    })
}

fn global_lib() -> Result<&'static HeifLib, String> {
    static LIB: OnceLock<Result<HeifLib, String>> = OnceLock::new();
    LIB.get_or_init(|| load_from(&app_dir()))
        .as_ref()
        .map_err(Clone::clone)
}

/// Copy a padded interleaved RGBA8 plane into a tightly packed `RgbaImage`.
///
/// # Safety
/// `src` must point to at least `height` rows, each with `stride` readable bytes,
/// and `stride >= width * 4`.
unsafe fn copy_rgba_rows(
    src: *const u8,
    width: usize,
    height: usize,
    stride: usize,
) -> Result<RgbaImage, String> {
    let row_bytes = width
        .checked_mul(4)
        .ok_or_else(|| "image row size overflow".to_string())?;
    if src.is_null() || width == 0 || height == 0 || stride < row_bytes {
        return Err("libheif returned an invalid RGBA plane".into());
    }
    let total = row_bytes
        .checked_mul(height)
        .ok_or_else(|| "image buffer size overflow".to_string())?;
    let mut rgba = vec![0u8; total];
    for y in 0..height {
        // SAFETY: caller guarantees `src` covers `y * stride + row_bytes` bytes
        let row = unsafe { std::slice::from_raw_parts(src.add(y * stride), row_bytes) };
        let dst = &mut rgba[y * row_bytes..(y + 1) * row_bytes];
        dst.copy_from_slice(row);
    }
    RgbaImage::from_raw(width as u32, height as u32, rgba)
        .ok_or_else(|| "libheif returned a short buffer".into())
}

fn decode_with(
    lib: &HeifLib,
    data: &[u8],
    max_side: u32,
    max_pixels: u64,
) -> Result<RgbaImage, String> {
    let f = &lib.f;
    // SAFETY: fresh context owned and freed on every exit path below
    let ctx = unsafe { (f.context_alloc)() };
    if ctx.is_null() {
        return Err("libheif could not allocate context".into());
    }
    struct CtxGuard<'a>(&'a Fns, *mut c_void);
    impl Drop for CtxGuard<'_> {
        fn drop(&mut self) {
            // SAFETY: allocated by context_alloc and released once
            unsafe { (self.0.context_free)(self.1) };
        }
    }
    let _ctx_guard = CtxGuard(f, ctx);

    let side_limit = max_side.clamp(1, i32::MAX as u32) as c_int;
    // SAFETY: live context; caps decoded image area to side_limit^2
    unsafe { (f.context_set_max_size)(ctx, side_limit) };

    // SAFETY: `data` outlives `_ctx_guard` (declared after `data`)
    unsafe { (f.context_read_mem)(ctx, data.as_ptr().cast(), data.len(), std::ptr::null()) }
        .into_result("failed to read HEIF/AVIF data")?;

    let mut handle: *mut c_void = std::ptr::null_mut();
    // SAFETY: live context, valid out-pointer
    unsafe { (f.context_primary_handle)(ctx, &mut handle) }
        .into_result("HEIF/AVIF has no primary image")?;
    if handle.is_null() {
        return Err("HEIF/AVIF returned a null image handle".into());
    }
    struct HandleGuard<'a>(&'a Fns, *mut c_void);
    impl Drop for HandleGuard<'_> {
        fn drop(&mut self) {
            // SAFETY: returned by context_primary_handle and released once
            unsafe { (self.0.handle_release)(self.1) };
        }
    }
    let _handle_guard = HandleGuard(f, handle);

    let mut img: *mut c_void = std::ptr::null_mut();
    // SAFETY: live handle, valid out-pointer; requests interleaved RGBA8
    unsafe {
        (f.decode_image)(
            handle,
            &mut img,
            HEIF_COLORSPACE_RGB,
            HEIF_CHROMA_INTERLEAVED_RGBA,
            std::ptr::null(),
        )
    }
    .into_result("HEIF/AVIF decode failed")?;
    if img.is_null() {
        return Err("libheif returned a null image".into());
    }
    struct ImageGuard<'a>(&'a Fns, *mut c_void);
    impl Drop for ImageGuard<'_> {
        fn drop(&mut self) {
            // SAFETY: returned by decode_image and released once
            unsafe { (self.0.image_release)(self.1) };
        }
    }
    let _img_guard = ImageGuard(f, img);

    // SAFETY: live decoded image; read dimensions from the decoded plane (not handle)
    let (w, h) = unsafe {
        (
            (f.image_get_width)(img, HEIF_CHANNEL_INTERLEAVED),
            (f.image_get_height)(img, HEIF_CHANNEL_INTERLEAVED),
        )
    };
    if w <= 0 || h <= 0 || (w as u64).saturating_mul(h as u64) > max_pixels {
        return Err(format!("HEIF/AVIF dimensions exceed limit: {w}x{h}"));
    }
    let mut stride: usize = 0;
    // SAFETY: live decoded image, valid out-pointer
    let ptr = unsafe { (f.image_get_plane_ro2)(img, HEIF_CHANNEL_INTERLEAVED, &mut stride) };
    // SAFETY: libheif keeps the plane valid until `_img_guard` drops
    unsafe { copy_rgba_rows(ptr, w as usize, h as usize, stride) }
}

/// Decode HEIC/HEIF/AVIF bytes into RGBA8 using runtime-loaded `libheif`.
pub fn decode_bytes(data: &[u8], max_side: u32, max_pixels: u64) -> Result<RgbaImage, String> {
    let lib = global_lib()?;
    decode_with(lib, data, max_side, max_pixels)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_dll_returns_clear_error() {
        let dir = tempfile::tempdir().expect("tempdir");
        let err = match load_from(dir.path()) {
            Ok(_) => panic!("expected missing DLL error"),
            Err(e) => e,
        };
        assert!(err.contains("HEIC/AVIF not supported"), "{err}");
    }

    #[test]
    fn copies_padded_rows_correctly() {
        // 2x2 image with stride 12 (8 bytes pixels + 4 bytes padding per row)
        let buf = [
            1u8, 2, 3, 255, 4, 5, 6, 255, 99, 99, 99, 99, 7, 8, 9, 255, 10, 11, 12, 255, 88, 88,
            88, 88,
        ];
        // SAFETY: `buf` holds 2 rows of 12 bytes
        let img = unsafe { copy_rgba_rows(buf.as_ptr(), 2, 2, 12) }.expect("copy");
        assert_eq!(
            img.as_raw(),
            &[1, 2, 3, 255, 4, 5, 6, 255, 7, 8, 9, 255, 10, 11, 12, 255]
        );
        // stride smaller than width * 4 is rejected
        assert!(unsafe { copy_rgba_rows(buf.as_ptr(), 2, 2, 7) }.is_err());
    }
}

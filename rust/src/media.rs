//! Still images and GIF/APNG frames, decoded off the UI thread.
//!
//! jpg/png/bmp/tiff/ico/webp/gif/apng: the `image` crate (EXIF orientation
//! applied, as Qt's AutoTransform did). heic/heif/avif: runtime-loaded
//! `libheif` + `libde265` (LGPL-3.0+) + `dav1d` (BSD-2-Clause), see `heif.rs`.
//! svg: resvg.

use std::io::{BufReader, Read};
use std::path::Path;
use std::time::Duration;

use image::{AnimationDecoder, DynamicImage, ImageDecoder, RgbaImage, imageops::FilterType};

/// Frames of an animation are kept at most this big (as the Python app did).
const ANIM_MAX_SIDE: u32 = 1280;
/// Stop collecting frames past this much memory (the frames decoded so far play).
const ANIM_MAX_BYTES: usize = 512 << 20;
/// Hard caps against malformed files / decompression bombs.
const MAX_HEIF_FILE_BYTES: u64 = 256 << 20;
const MAX_SVG_FILE_BYTES: u64 = 64 << 20;
const MAX_ICO_FILE_BYTES: u64 = 64 << 20;
const MAX_IMAGE_DIM: u32 = 16_384;
const MAX_IMAGE_PIXELS: u64 = 100_000_000;

pub enum Decoded {
    Still(RgbaImage),
    /// frames with their display time
    Anim(Vec<(RgbaImage, Duration)>),
}

fn ext(path: &Path) -> String {
    path.extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default()
}

fn check_dims(w: u32, h: u32, label: &str) -> Result<(), String> {
    if w == 0 || h == 0 || w > MAX_IMAGE_DIM || h > MAX_IMAGE_DIM {
        return Err(format!("{label} dimensions out of bounds: {w}x{h}"));
    }
    if (w as u64).saturating_mul(h as u64) > MAX_IMAGE_PIXELS {
        return Err(format!("{label} pixel count exceeds limit: {w}x{h}"));
    }
    Ok(())
}

fn read_capped(path: &Path, max_bytes: u64) -> Result<Vec<u8>, String> {
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let meta = file.metadata().map_err(|e| e.to_string())?;
    if meta.len() > max_bytes {
        return Err(format!(
            "file exceeds size limit ({} > {max_bytes} bytes)",
            meta.len()
        ));
    }
    let mut data = Vec::with_capacity(meta.len().min(max_bytes) as usize);
    file.take(max_bytes + 1)
        .read_to_end(&mut data)
        .map_err(|e| e.to_string())?;
    if data.len() as u64 > max_bytes {
        return Err(format!("file exceeds size limit ({max_bytes} bytes)"));
    }
    Ok(data)
}

fn fit(img: RgbaImage, max_side: u32) -> RgbaImage {
    let (w, h) = img.dimensions();
    if w.max(h) <= max_side {
        return img;
    }
    let s = max_side as f64 / w.max(h) as f64;
    let (nw, nh) = (
        ((w as f64 * s) as u32).max(1),
        ((h as f64 * s) as u32).max(1),
    );
    image::imageops::resize(&img, nw, nh, FilterType::Triangle)
}

fn image_limits() -> image::Limits {
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_IMAGE_DIM);
    limits.max_image_height = Some(MAX_IMAGE_DIM);
    // like the Python app's QImageReader.setAllocationLimit(1024): big photos must open
    limits.max_alloc = Some(1 << 30);
    limits
}

fn open_reader(path: &Path) -> Result<image::ImageReader<BufReader<std::fs::File>>, String> {
    let mut r = image::ImageReader::open(path)
        .map_err(|e| e.to_string())?
        .with_guessed_format()
        .map_err(|e| e.to_string())?;
    r.limits(image_limits());
    Ok(r)
}

fn decode_raster(path: &Path) -> Result<RgbaImage, String> {
    let mut decoder = open_reader(path)?
        .into_decoder()
        .map_err(|e| e.to_string())?;
    let (w, h) = decoder.dimensions();
    check_dims(w, h, "image")?;
    let orientation = decoder
        .orientation()
        .unwrap_or(image::metadata::Orientation::NoTransforms);
    let mut img = DynamicImage::from_decoder(decoder).map_err(|e| e.to_string())?;
    img.apply_orientation(orientation);
    Ok(img.into_rgba8())
}

fn decode_heif(path: &Path) -> Result<RgbaImage, String> {
    let data = read_capped(path, MAX_HEIF_FILE_BYTES)?;
    crate::heif::decode_bytes(&data, MAX_IMAGE_DIM, MAX_IMAGE_PIXELS)
}

fn decode_svg(path: &Path) -> Result<RgbaImage, String> {
    let data = read_capped(path, MAX_SVG_FILE_BYTES)?;
    let tree = resvg::usvg::Tree::from_data(&data, &resvg::usvg::Options::default())
        .map_err(|e| e.to_string())?;
    let size = tree.size().to_int_size();
    check_dims(size.width(), size.height(), "SVG")?;
    let mut pixmap =
        resvg::tiny_skia::Pixmap::new(size.width(), size.height()).ok_or("empty SVG")?;
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::default(),
        &mut pixmap.as_mut(),
    );
    let rgba: Vec<u8> = pixmap
        .pixels()
        .iter()
        .flat_map(|p| {
            let c = p.demultiply();
            [c.red(), c.green(), c.blue(), c.alpha()]
        })
        .collect();
    RgbaImage::from_raw(size.width(), size.height(), rgba).ok_or_else(|| "SVG render failed".into())
}

/// The `image` ICO decoder rejects an embedded PNG that is not RGBA (Pillow and
/// many tools write RGB): decode the largest embedded PNG directly instead.
fn ico_png(path: &Path) -> Option<RgbaImage> {
    let data = read_capped(path, MAX_ICO_FILE_BYTES).ok()?;
    let count = u16::from_le_bytes([*data.get(4)?, *data.get(5)?]) as usize;
    (0..count)
        .filter_map(|i| {
            let e = data.get(6 + i * 16..6 + i * 16 + 16)?;
            let (size, offset) = (
                u32::from_le_bytes(e[8..12].try_into().ok()?) as usize,
                u32::from_le_bytes(e[12..16].try_into().ok()?) as usize,
            );
            let slice = data.get(offset..offset.checked_add(size)?)?;
            let mut r = image::ImageReader::with_format(
                std::io::Cursor::new(slice),
                image::ImageFormat::Png,
            );
            r.limits(image_limits());
            r.decode().ok()
        })
        .max_by_key(|img| img.width() * img.height())
        .map(DynamicImage::into_rgba8)
}

/// True when the file starts with an ISO BMFF `ftyp` box (HEIF/HEIC/AVIF).
fn looks_like_heif(path: &Path) -> bool {
    let Ok(mut f) = std::fs::File::open(path) else {
        return false;
    };
    let mut head = [0u8; 12];
    f.read_exact(&mut head).is_ok() && &head[4..8] == b"ftyp"
}

/// First frame (or the only one) of any supported still/animated file.
fn decode_first(path: &Path) -> Result<RgbaImage, String> {
    match ext(path).as_str() {
        "heic" | "heif" | "avif" => decode_heif(path),
        "svg" => decode_svg(path),
        "ico" => decode_raster(path).or_else(|e| ico_png(path).ok_or(e)),
        _ => decode_raster(path).or_else(|e| {
            if looks_like_heif(path) {
                decode_heif(path)
            } else {
                Err(e)
            }
        }),
    }
}

fn delay_of(f: &image::Frame) -> Duration {
    let (n, d) = f.delay().numer_denom_ms();
    let ms = if d == 0 || n == 0 {
        100
    } else {
        (n / d).clamp(20, 10_000)
    };
    Duration::from_millis(ms as u64)
}

/// Decode animation frames, resizing each frame immediately to `frame_cap`
/// before accumulating it so peak memory stays bounded. Returns `Ok(None)` when
/// the file is actually a still image (e.g. a plain PNG named `.apng`).
fn decode_anim(path: &Path, frame_cap: u32) -> Result<Decoded, String> {
    let format = open_reader(path)?.format();
    let file = BufReader::new(std::fs::File::open(path).map_err(|e| e.to_string())?);
    let mut frames: Vec<(RgbaImage, Duration)> = Vec::new();
    let mut bytes = 0usize;
    let mut push = |f: Result<image::Frame, image::ImageError>| -> Result<bool, String> {
        let f = f.map_err(|e| e.to_string())?;
        let delay = delay_of(&f);
        let (w, h) = f.buffer().dimensions();
        check_dims(w, h, "animation frame")?;
        let resized = fit(f.into_buffer(), frame_cap);
        bytes = bytes.saturating_add(resized.as_raw().len());
        frames.push((resized, delay));
        Ok(bytes < ANIM_MAX_BYTES)
    };
    match format {
        Some(image::ImageFormat::Gif) => {
            let mut dec = image::codecs::gif::GifDecoder::new(file).map_err(|e| e.to_string())?;
            dec.set_limits(image_limits()).map_err(|e| e.to_string())?;
            let (w, h) = dec.dimensions();
            check_dims(w, h, "GIF")?;
            for f in dec.into_frames() {
                if !push(f)? {
                    break;
                }
            }
        }
        Some(image::ImageFormat::Png) => {
            let mut d = image::codecs::png::PngDecoder::new(file).map_err(|e| e.to_string())?;
            d.set_limits(image_limits()).map_err(|e| e.to_string())?;
            let (w, h) = d.dimensions();
            check_dims(w, h, "PNG")?;
            if !d.is_apng().unwrap_or(false) {
                // Plain PNG named `.apng`: decode directly using this same decoder.
                let orientation = d
                    .orientation()
                    .unwrap_or(image::metadata::Orientation::NoTransforms);
                let mut img = DynamicImage::from_decoder(d).map_err(|e| e.to_string())?;
                img.apply_orientation(orientation);
                return Ok(Decoded::Still(fit(img.into_rgba8(), frame_cap)));
            }
            for f in d.apng().map_err(|e| e.to_string())?.into_frames() {
                if !push(f)? {
                    break;
                }
            }
        }
        _ => return Ok(Decoded::Still(fit(decode_first(path)?, frame_cap))),
    }
    match frames.len() {
        0 => Ok(Decoded::Still(fit(decode_first(path)?, frame_cap))),
        1 => {
            let (img, _) = frames.pop().expect("len is 1");
            Ok(Decoded::Still(img))
        }
        _ => Ok(Decoded::Anim(frames)),
    }
}

/// Decode `path` for the main view; images larger than `max_side` (the GPU's
/// texture limit) are scaled down.
// shortcut: a photo larger than the GPU texture limit is shown scaled down,
// not tiled; tile it if users zoom into >8K images.
pub fn decode(path: &Path, animated: bool, max_side: u32) -> Result<Decoded, String> {
    if animated {
        return decode_anim(path, ANIM_MAX_SIDE.min(max_side));
    }
    Ok(Decoded::Still(fit(decode_first(path)?, max_side)))
}

/// A small thumbnail (`px` on the long side) for the sidebar.
pub fn thumbnail(path: &Path, px: u32) -> Result<RgbaImage, String> {
    Ok(DynamicImage::ImageRgba8(decode_first(path)?)
        .thumbnail(px, px)
        .into_rgba8())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn broken_and_missing_files_are_errors_not_panics() {
        let dir = tempfile::tempdir().expect("tmp");
        for name in ["bad.jpg", "bad.gif", "bad.heic", "bad.svg", "bad.png"] {
            std::fs::write(dir.path().join(name), b"not an image").expect("write");
            assert!(
                decode(&dir.path().join(name), name.ends_with("gif"), 4096).is_err(),
                "{name}"
            );
        }
        assert!(decode(&dir.path().join("missing.png"), false, 4096).is_err());
        // a real 3-frame GIF animates, with the 100 ms fallback for a 0 delay
        let frame =
            |c: u8| image::Frame::new(RgbaImage::from_pixel(4, 3, image::Rgba([c, 0, 0, 255])));
        let mut buf = Vec::new();
        image::codecs::gif::GifEncoder::new(&mut buf)
            .encode_frames([frame(10), frame(90), frame(200)])
            .expect("gif");
        std::fs::write(dir.path().join("a.gif"), &buf).expect("write");
        match decode(&dir.path().join("a.gif"), true, 4096).expect("gif decodes") {
            Decoded::Anim(f) => assert_eq!((f.len(), f[0].0.dimensions()), (3, (4, 3))),
            Decoded::Still(_) => panic!("expected an animation"),
        }
    }

    #[test]
    fn svg_huge_dimensions_are_rejected_before_allocation() {
        let dir = tempfile::tempdir().expect("tmp");
        let svg = dir.path().join("bomb.svg");
        std::fs::write(
            &svg,
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="50000" height="50000"></svg>"#,
        )
        .expect("write");
        let err = match decode(&svg, false, 4096) {
            Ok(_) => panic!("huge SVG must be rejected"),
            Err(e) => e,
        };
        assert!(err.contains("dimensions out of bounds"), "{err}");
    }

    #[test]
    fn plain_png_named_apng_decodes_as_still_and_gif_fits_frames() {
        let dir = tempfile::tempdir().expect("tmp");
        let apng = dir.path().join("plain.apng");
        RgbaImage::from_pixel(8, 6, image::Rgba([1, 2, 3, 255]))
            .save_with_format(&apng, image::ImageFormat::Png)
            .expect("save png");
        match decode(&apng, true, 4096).expect("plain apng decodes") {
            Decoded::Still(img) => assert_eq!(img.dimensions(), (8, 6)),
            Decoded::Anim(_) => panic!("expected still image"),
        }
        // GIF frame resize uses `max_side` cap immediately.
        let frame =
            |c: u8| image::Frame::new(RgbaImage::from_pixel(40, 20, image::Rgba([c, 0, 0, 255])));
        let mut buf = Vec::new();
        image::codecs::gif::GifEncoder::new(&mut buf)
            .encode_frames([frame(10), frame(90)])
            .expect("gif");
        let gif = dir.path().join("big.gif");
        std::fs::write(&gif, &buf).expect("write");
        match decode(&gif, true, 10).expect("gif decodes") {
            Decoded::Anim(f) => assert_eq!(f[0].0.dimensions(), (10, 5)),
            Decoded::Still(_) => panic!("expected anim"),
        }
    }

    #[test]
    fn jfif_and_jpe_extensions_decode_as_jpeg() {
        let dir = tempfile::tempdir().expect("tmp");
        for name in ["photo.jfif", "photo.JPE"] {
            let p = dir.path().join(name);
            assert_eq!(crate::playlist::classify(&p), crate::playlist::Kind::Image);
            image::RgbImage::from_pixel(6, 4, image::Rgb([20, 120, 220]))
                .save_with_format(&p, image::ImageFormat::Jpeg)
                .expect("save jpeg");
            match decode(&p, false, 4096).expect("jfif/jpe decodes") {
                Decoded::Still(img) => assert_eq!(img.dimensions(), (6, 4)),
                Decoded::Anim(_) => panic!("expected still image"),
            }
        }
    }
}

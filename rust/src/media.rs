//! Still images and GIF/APNG frames, decoded off the UI thread.
//!
//! jpg/png/bmp/tiff/ico/webp/gif/apng: the `image` crate (EXIF orientation
//! applied, as Qt's AutoTransform did). heic/heif/avif: the pure-Rust `heic`
//! crate (HEVC + AV1 via rav1d), replacing Pillow + pillow-heif. svg: resvg.

use std::io::BufReader;
use std::path::Path;
use std::time::Duration;

use image::{AnimationDecoder, DynamicImage, ImageDecoder, RgbaImage, imageops::FilterType};

/// Frames of an animation are kept at most this big (as the Python app did).
const ANIM_MAX_SIDE: u32 = 1280;
/// Stop collecting frames past this much memory (the frames decoded so far play).
const ANIM_MAX_BYTES: usize = 512 << 20;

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

fn open_reader(path: &Path) -> Result<image::ImageReader<BufReader<std::fs::File>>, String> {
    let mut r = image::ImageReader::open(path)
        .map_err(|e| e.to_string())?
        .with_guessed_format()
        .map_err(|e| e.to_string())?;
    // like the Python app's QImageReader.setAllocationLimit(1024): big photos must open
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(1 << 30);
    r.limits(limits);
    Ok(r)
}

fn decode_raster(path: &Path) -> Result<RgbaImage, String> {
    let mut decoder = open_reader(path)?
        .into_decoder()
        .map_err(|e| e.to_string())?;
    let orientation = decoder
        .orientation()
        .unwrap_or(image::metadata::Orientation::NoTransforms);
    let mut img = DynamicImage::from_decoder(decoder).map_err(|e| e.to_string())?;
    img.apply_orientation(orientation);
    Ok(img.into_rgba8())
}

fn decode_heif(path: &Path) -> Result<RgbaImage, String> {
    let data = std::fs::read(path).map_err(|e| e.to_string())?;
    let out = heic::DecoderConfig::new()
        .decode(&data, heic::PixelLayout::Rgba8)
        .map_err(|e| e.to_string())?;
    RgbaImage::from_raw(out.width, out.height, out.data)
        .ok_or_else(|| "decoder returned a short buffer".into())
}

fn decode_svg(path: &Path) -> Result<RgbaImage, String> {
    let data = std::fs::read(path).map_err(|e| e.to_string())?;
    let tree = resvg::usvg::Tree::from_data(&data, &resvg::usvg::Options::default())
        .map_err(|e| e.to_string())?;
    let size = tree.size().to_int_size();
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
    let data = std::fs::read(path).ok()?;
    let count = u16::from_le_bytes([*data.get(4)?, *data.get(5)?]) as usize;
    (0..count)
        .filter_map(|i| {
            let e = data.get(6 + i * 16..6 + i * 16 + 16)?;
            let (size, offset) = (
                u32::from_le_bytes(e[8..12].try_into().ok()?) as usize,
                u32::from_le_bytes(e[12..16].try_into().ok()?) as usize,
            );
            image::load_from_memory_with_format(
                data.get(offset..offset.checked_add(size)?)?,
                image::ImageFormat::Png,
            )
            .ok()
        })
        .max_by_key(|img| img.width() * img.height())
        .map(DynamicImage::into_rgba8)
}

/// First frame (or the only one) of any supported still/animated file.
fn decode_first(path: &Path) -> Result<RgbaImage, String> {
    match ext(path).as_str() {
        "heic" | "heif" | "avif" => decode_heif(path),
        "svg" => decode_svg(path),
        "ico" => decode_raster(path).or_else(|e| ico_png(path).ok_or(e)),
        _ => decode_raster(path),
    }
}

fn frames_of(path: &Path) -> Result<Vec<image::Frame>, String> {
    let file = BufReader::new(std::fs::File::open(path).map_err(|e| e.to_string())?);
    let mut frames = Vec::new();
    let mut bytes = 0usize;
    let mut push = |f: Result<image::Frame, image::ImageError>| -> Result<bool, String> {
        let f = f.map_err(|e| e.to_string())?;
        bytes += f.buffer().len();
        frames.push(f);
        Ok(bytes < ANIM_MAX_BYTES)
    };
    let header = {
        let mut r = open_reader(path)?;
        r.no_limits();
        r.format()
    };
    match header {
        Some(image::ImageFormat::Gif) => {
            for f in image::codecs::gif::GifDecoder::new(file)
                .map_err(|e| e.to_string())?
                .into_frames()
            {
                if !push(f)? {
                    break;
                }
            }
        }
        Some(image::ImageFormat::Png) => {
            let d = image::codecs::png::PngDecoder::new(file).map_err(|e| e.to_string())?;
            if !d.is_apng().unwrap_or(false) {
                return Ok(Vec::new()); // a plain PNG named .apng: shown as a still
            }
            for f in d.apng().map_err(|e| e.to_string())?.into_frames() {
                if !push(f)? {
                    break;
                }
            }
        }
        _ => return Ok(Vec::new()),
    }
    Ok(frames)
}

/// Decode `path` for the main view; images larger than `max_side` (the GPU's
/// texture limit) are scaled down.
// shortcut: a photo larger than the GPU texture limit is shown scaled down,
// not tiled; tile it if users zoom into >8K images.
pub fn decode(path: &Path, animated: bool, max_side: u32) -> Result<Decoded, String> {
    if animated {
        let frames = frames_of(path)?;
        if frames.len() > 1 {
            return Ok(Decoded::Anim(
                frames
                    .into_iter()
                    .map(|f| {
                        let (n, d) = f.delay().numer_denom_ms();
                        let ms = if d == 0 || n == 0 {
                            100
                        } else {
                            (n / d).clamp(20, 10_000)
                        };
                        (
                            fit(f.into_buffer(), ANIM_MAX_SIDE.min(max_side)),
                            Duration::from_millis(ms as u64),
                        )
                    })
                    .collect(),
            ));
        }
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
        let dir = std::env::temp_dir().join(format!("onyx-media-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("tmp");
        for name in ["bad.jpg", "bad.gif", "bad.heic", "bad.svg", "bad.png"] {
            std::fs::write(dir.join(name), b"not an image").expect("write");
            assert!(
                decode(&dir.join(name), name.ends_with("gif"), 4096).is_err(),
                "{name}"
            );
        }
        assert!(decode(&dir.join("missing.png"), false, 4096).is_err());
        // a real 3-frame GIF animates, with the 100 ms fallback for a 0 delay
        let frame =
            |c: u8| image::Frame::new(RgbaImage::from_pixel(4, 3, image::Rgba([c, 0, 0, 255])));
        let mut buf = Vec::new();
        image::codecs::gif::GifEncoder::new(&mut buf)
            .encode_frames([frame(10), frame(90), frame(200)])
            .expect("gif");
        std::fs::write(dir.join("a.gif"), &buf).expect("write");
        match decode(&dir.join("a.gif"), true, 4096).expect("gif decodes") {
            Decoded::Anim(f) => assert_eq!((f.len(), f[0].0.dimensions()), (3, (4, 3))),
            Decoded::Still(_) => panic!("expected an animation"),
        }
        let _ = std::fs::remove_dir_all(dir);
    }
}

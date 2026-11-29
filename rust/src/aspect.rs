//! Video "format" (frame ratio), ported from `onyxview/aspect.py`.
//!
//! stretch: the picture is squeezed to the ratio; crop: the picture is cut to
//! the ratio; canvas: a frame of that ratio holds the video using Fit / Fill.
//! libVLC did the stretching/cropping in Python; here `video_geometry` turns
//! the same rules into a destination rectangle and a texture UV rectangle.

pub const MODES: [&str; 3] = ["stretch", "crop", "canvas"];

/// (label, w, h) grouped for the menu: landscape | portrait | square | cinema.
pub const PRESET_GROUPS: &[&[(&str, i64, i64)]] = &[
    &[
        ("16:9", 16, 9),
        ("4:3", 4, 3),
        ("16:10", 16, 10),
        ("3:2", 3, 2),
        ("5:4", 5, 4),
        ("21:9", 21, 9),
        ("2:1", 2, 1),
    ],
    &[
        ("9:16", 9, 16),
        ("3:4", 3, 4),
        ("10:16", 10, 16),
        ("2:3", 2, 3),
        ("4:5", 4, 5),
        ("9:21", 9, 21),
        ("1:2", 1, 2),
    ],
    &[("1:1", 1, 1)],
    &[
        ("1.85:1", 185, 100),
        ("2.35:1", 235, 100),
        ("2.39:1", 239, 100),
    ],
];

fn gcd(a: u128, b: u128) -> u128 {
    if b == 0 { a } else { gcd(b, a % b) }
}

/// A non-negative decimal like "1.85" as a reduced fraction.
fn decimal(s: &str) -> Option<(u128, u128)> {
    let (int, frac) = s.split_once('.').unwrap_or((s, ""));
    let ok = |t: &str| !t.is_empty() && t.bytes().all(|b| b.is_ascii_digit());
    // 18 digits keep every product below u128::MAX
    if !ok(int) || (s.contains('.') && !ok(frac)) || int.len() + frac.len() > 18 {
        return None;
    }
    let den = 10u128.pow(frac.len() as u32);
    let num: u128 = format!("{int}{frac}").parse().ok()?;
    let g = gcd(num, den).max(1);
    Some((num / g, den / g))
}

/// CPython's `Fraction.limit_denominator`.
fn limit_denominator(n0: u128, d0: u128, max_den: u128) -> (u128, u128) {
    if d0 <= max_den {
        return (n0, d0);
    }
    let (mut p0, mut q0, mut p1, mut q1) = (0u128, 1u128, 1u128, 0u128);
    let (mut n, mut d) = (n0, d0);
    loop {
        let a = n / d;
        let q2 = q0 + a * q1;
        if q2 > max_den {
            break;
        }
        (p0, q0, p1, q1) = (p1, q1, p0 + a * p1, q2);
        (n, d) = (d, n - a * d);
    }
    let k = (max_den - q0) / q1;
    if 2 * d * (q0 + k * q1) <= d0 {
        (p1, q1)
    } else {
        (p0 + k * p1, q0 + k * q1)
    }
}

/// '16:9' '16/9' '16x9' '16×9' '1.85' '2.35:1' '۱۶:۹' '1080x1920' -> (w, h).
pub fn parse_ratio(text: &str) -> Option<(i64, i64)> {
    let s: String = text
        .chars()
        .map(|c| match c as u32 {
            0x6F0..=0x6F9 => char::from(b'0' + (c as u32 - 0x6F0) as u8),
            0x660..=0x669 => char::from(b'0' + (c as u32 - 0x660) as u8),
            _ => c,
        })
        .collect::<String>()
        .trim()
        .to_lowercase()
        .replace(['٫', '،', ','], ".")
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    let ((an, ad), (bn, bd)) = match s.find([':', '/', 'x', '×', '÷']) {
        Some(i) => {
            let sep = s[i..].chars().next()?.len_utf8();
            (decimal(&s[..i])?, decimal(&s[i + sep..])?)
        }
        None => (decimal(&s)?, (1, 1)),
    };
    if an == 0 || bn == 0 {
        return None;
    }
    // r = a / b, kept exact; 0.1 <= r <= 10
    let (rn, rd) = (an * bd, ad * bn);
    if rn * 10 < rd || rn > rd * 10 {
        return None;
    }
    if ad == 1 && bd == 1 && an.max(bn) <= 32 {
        return Some((an as i64, bn as i64)); // small whole numbers stay as typed
    }
    let g = gcd(rn, rd);
    let (w, h) = limit_denominator(rn / g, rd / g, 1000);
    (w > 0 && h > 0).then_some((w as i64, h as i64))
}

fn strip_num(t: String) -> String {
    t.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// '16:9', '9:16', '2.35:1' (decimal when the reduced integers are unwieldy).
pub fn format_ratio(w: i64, h: i64) -> String {
    if w <= 0 || h <= 0 {
        return String::new();
    }
    if w.max(h) <= 32 {
        return format!("{w}:{h}");
    }
    let g = gcd(w as u128, h as u128) as i64;
    let (a, b) = (w / g, h / g);
    if a.max(b) <= 32 {
        return format!("{a}:{b}");
    }
    let r = w as f64 / h as f64;
    if r >= 1.0 {
        format!("{}:1", strip_num(format!("{r:.2}")))
    } else {
        format!("1:{}", strip_num(format!("{:.2}", 1.0 / r)))
    }
}

/// Largest centred (x, y, w, h) of aspect w:h inside cw x ch.
pub fn fit_rect(cw: i64, ch: i64, w: i64, h: i64) -> (i64, i64, i64, i64) {
    if cw <= 0 || ch <= 0 || w <= 0 || h <= 0 {
        return (0, 0, cw.max(0), ch.max(0));
    }
    let s = (cw as f64 / w as f64).min(ch as f64 / h as f64);
    let tw = cw.min(1.max((w as f64 * s + 0.5) as i64));
    let th = ch.min(1.max((h as f64 * s + 0.5) as i64));
    ((cw - tw).div_euclid(2), (ch - th).div_euclid(2), tw, th)
}

#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Aspect {
    /// "" = Auto (the video's own shape)
    pub mode: String,
    pub w: i64,
    pub h: i64,
}

impl Aspect {
    pub fn new(mode: &str, w: i64, h: i64) -> Self {
        Self {
            mode: mode.into(),
            w,
            h,
        }
    }
    pub fn active(&self) -> bool {
        MODES.contains(&self.mode.as_str()) && self.w > 0 && self.h > 0
    }
    pub fn label(&self) -> String {
        if self.active() {
            format_ratio(self.w, self.h)
        } else {
            String::new()
        }
    }
    pub fn to_setting(&self) -> String {
        if self.active() {
            format!("{}|{}|{}", self.mode, self.w, self.h)
        } else {
            String::new()
        }
    }
    pub fn from_setting(value: &str) -> Self {
        let parts: Vec<&str> = value.split('|').collect();
        if let [mode, w, h] = parts[..]
            && let (Ok(w), Ok(h)) = (w.trim().parse(), h.trim().parse())
        {
            let a = Aspect::new(mode, w, h);
            if a.active() {
                return a;
            }
        }
        Aspect::default()
    }
}

/// (x, y, w, h)
pub type Rect4 = (f32, f32, f32, f32);

/// Where to draw a `vw` x `vh` video inside `area` (x, y, w, h) and which part
/// of the texture to show: (dest rect, uv rect as (u0, v0, u1, v1)).
pub fn video_geometry(
    area: (f32, f32, f32, f32),
    vw: f32,
    vh: f32,
    aspect: &Aspect,
    fill: bool,
) -> (Rect4, Rect4) {
    let (ax, ay, aw, ah) = area;
    let full = (0.0, 0.0, 1.0, 1.0);
    if vw <= 0.0 || vh <= 0.0 || aw <= 0.0 || ah <= 0.0 {
        return (area, full);
    }
    let frame = if aspect.active() {
        let (x, y, w, h) = fit_rect(aw as i64, ah as i64, aspect.w, aspect.h);
        (ax + x as f32, ay + y as f32, w as f32, h as f32)
    } else {
        area
    };
    // UV window of the frame's ratio, centred: the picture is cut, not squeezed
    let crop = |fw: f32, fh: f32| {
        let (r, vr) = (fw / fh, vw / vh);
        if vr > r {
            let u = r / vr;
            (0.5 - u / 2.0, 0.0, 0.5 + u / 2.0, 1.0)
        } else {
            let v = vr / r;
            (0.0, 0.5 - v / 2.0, 1.0, 0.5 + v / 2.0)
        }
    };
    let fit = |f: (f32, f32, f32, f32)| {
        let (x, y, w, h) = fit_rect(f.2 as i64, f.3 as i64, vw.round() as i64, vh.round() as i64);
        (f.0 + x as f32, f.1 + y as f32, w as f32, h as f32)
    };
    match aspect.mode.as_str() {
        "stretch" if aspect.active() => (frame, full),
        "crop" if aspect.active() => (frame, crop(frame.2, frame.3)),
        // Auto and canvas: Fill covers the frame, Fit letterboxes inside it
        _ if fill => (frame, crop(frame.2, frame.3)),
        _ => (fit(frame), full),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn geometry_follows_the_python_modes() {
        let area = (0.0, 0.0, 1600.0, 900.0);
        let a = Aspect::default();
        // a 4:3 video fitted: pillarboxed, whole picture
        assert_eq!(
            video_geometry(area, 640.0, 480.0, &a, false),
            ((200.0, 0.0, 1200.0, 900.0), (0.0, 0.0, 1.0, 1.0))
        );
        // filled: covers the window, top and bottom cut
        let (d, uv) = video_geometry(area, 640.0, 480.0, &a, true);
        assert_eq!(d, area);
        assert!((uv.1 - 0.125).abs() < 1e-6 && (uv.3 - 0.875).abs() < 1e-6);
        // stretch to 1:1: square frame, whole (distorted) picture
        let s = Aspect::new("stretch", 1, 1);
        assert_eq!(
            video_geometry(area, 640.0, 480.0, &s, true),
            ((350.0, 0.0, 900.0, 900.0), (0.0, 0.0, 1.0, 1.0))
        );
    }
}

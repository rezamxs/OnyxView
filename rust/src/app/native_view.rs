//! libVLC's native video window inside the egui window: which output a
//! video gets, keeping the window on the picture's place every frame, and
//! cutting egui's floating layers (bar, toast, menus, tooltips, dialogs)
//! out of it so they show above the picture (see `native.rs`).

use super::*;
use crate::native::{Hole, IRect};

/// Corner radius (points) of the panels whose shape we know; other layers
/// get the theme's window / menu radius.
fn known_radius(id: egui::Id) -> Option<u8> {
    [("bar", 20), ("toast", 18), ("info", 14)]
        .into_iter()
        .find(|(name, _)| egui::Id::unique(*name) == id)
        .map(|(_, r)| r)
}

fn gcd_u32(mut a: u32, mut b: u32) -> u32 {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a.max(1)
}

/// Crop geometry string ("W:H") for libVLC's native output when Fill or Crop
/// cuts the picture, so libVLC crops internally and keeps subtitles inside the
/// visible frame instead of letting an oversized child HWND clip them off.
fn native_crop_ratio(frame: Rect, uv: aspect::Rect4, aspect: &Aspect) -> Option<String> {
    let cropped = uv.0 > 0.002 || uv.1 > 0.002 || uv.2 < 0.998 || uv.3 < 0.998;
    if !cropped {
        return None;
    }
    if matches!(aspect.mode.as_str(), "crop" | "canvas") && aspect.active() {
        return Some(format!("{}:{}", aspect.w, aspect.h));
    }
    let w = frame.width().round().max(1.0) as u32;
    let h = frame.height().round().max(1.0) as u32;
    let g = gcd_u32(w, h);
    Some(format!("{}:{}", w / g, h / g))
}

impl OnyxApp {
    /// Video through libVLC's own output (the default), unless the
    /// compatibility setting or `ONYXVIEW_VIDEO_OUT=vmem` asks for frames
    /// drawn by the app, or the native window cannot exist.
    pub(super) fn native_wanted(&self) -> bool {
        !self.prefs.video_in_app
            && self.main_hwnd.is_some()
            && !std::env::var("ONYXVIEW_VIDEO_OUT").is_ok_and(|v| v.eq_ignore_ascii_case("vmem"))
    }

    /// The output for a file of `kind` about to be opened.
    pub(super) fn output_for(&mut self, kind: Kind) -> vlc::Output {
        if kind != Kind::Video || !self.native_wanted() {
            return vlc::Output::Memory;
        }
        if self.video_host.is_none()
            && let Some(parent) = self.main_hwnd
        {
            let host = VideoHost::new(parent);
            if let Err(e) = &host {
                log::error!("{e}: drawing video in the app instead");
            }
            self.video_host = Some(host);
        }
        match &self.video_host {
            Some(Ok(h)) => vlc::Output::Native(h.hwnd()),
            _ => vlc::Output::Memory,
        }
    }

    /// The current video plays through the native window.
    pub(super) fn native_video(&self) -> bool {
        self.media_active
            && self.kind() == Some(Kind::Video)
            && matches!(&self.engine, Some(Ok(e)) if matches!(e.output(), vlc::Output::Native(_)))
    }

    /// Where the native picture goes inside `area` (points), from the same
    /// rules as the in-app drawing (`aspect::video_geometry`). When Fill/Crop
    /// cuts the picture, libVLC crops internally (`set_crop`) while the video
    /// child window stays fitted to `frame` so subtitles are never clipped off.
    pub(super) fn place_native(&mut self, area: Rect) {
        let (vw, vh) = self.video_aspect;
        let (frame, crop) = if vw > 0 && vh > 0 {
            let (d, uv) = aspect::video_geometry(
                (area.min.x, area.min.y, area.width(), area.height()),
                vw as f32,
                vh as f32,
                &self.prefs.aspect,
                self.prefs.video_fill,
            );
            let f = Rect::from_min_size(pos2(d.0, d.1), vec2(d.2, d.3));
            let crop = native_crop_ratio(f, uv, &self.prefs.aspect);
            (f, crop)
        } else {
            (area, None) // size not known yet: libVLC letterboxes itself
        };
        self.video_crop = crop;
        self.video_place = Some((frame, frame));
    }

    /// Every egui layer above the page that is drawn this frame, as holes
    /// in the native picture (main window client pixels).
    fn overlay_holes(&self, ctx: &egui::Context, ppp: f32) -> Vec<Hole> {
        let style = ctx.global_style();
        let (window_r, menu_r) = (
            style.visuals.window_corner_radius.nw,
            style.visuals.menu_corner_radius.nw,
        );
        let layers = ctx.memory(|m| m.areas().visible_layer_ids());
        let mut holes = Vec::new();
        for layer in layers {
            if layer.order == egui::Order::Background {
                continue;
            }
            // drawn THIS frame (the visible set also holds last frame's)
            if !ctx.graphics(|g| g.get(layer).is_some_and(|p| !p.is_empty())) {
                continue;
            }
            let Some(rect) = ctx.memory(|m| m.area_rect(layer.id)) else {
                continue;
            };
            let radius = known_radius(layer.id).unwrap_or(match layer.order {
                egui::Order::Middle => window_r,
                _ => menu_r,
            });
            holes.push(Hole {
                rect: IRect::from_points((rect.min.x, rect.min.y), (rect.max.x, rect.max.y), ppp),
                radius: (radius as f32 * ppp).round() as i32,
            });
        }
        holes.sort_by_key(|h| (h.rect.x, h.rect.y, h.rect.w, h.rect.h));
        holes
    }

    /// After the UI is laid out: move/size/show the native window (or hide
    /// it), cut the floating layers out of it, and give libVLC the forced
    /// shape of a Stretch format.
    pub(super) fn sync_video_window(&mut self, ctx: &egui::Context) {
        let place = self.video_place.take().filter(|_| self.native_video());
        let ppp = ctx.pixels_per_point();
        let holes = if place.is_some() {
            self.overlay_holes(ctx, ppp)
        } else {
            Vec::new()
        };
        let stretch = (self.prefs.aspect.mode == "stretch" && self.prefs.aspect.active())
            .then(|| format!("{}:{}", self.prefs.aspect.w, self.prefs.aspect.h));
        if place.is_some()
            && self.video_aspect.0 > 0
            && let Some(Ok(e)) = self.engine.as_mut()
        {
            e.set_aspect(stretch.as_deref());
            e.set_crop(self.video_crop.as_deref());
        }
        let Some(Ok(host)) = self.video_host.as_mut() else {
            return;
        };
        match place {
            Some((frame, picture)) => {
                let px = |r: Rect| IRect::from_points((r.min.x, r.min.y), (r.max.x, r.max.y), ppp);
                host.place(px(frame), px(picture), &holes);
            }
            None => host.hide(),
        }
    }

    /// GUI smoke run: what the SCREEN shows where the window is (Windows
    /// composes libVLC's Direct3D picture and egui's drawing there; egui's
    /// own screenshot only has egui's part). Saved next to the report;
    /// the numbers describe the native picture's area.
    pub(super) fn screen_check(&self, path: PathBuf) -> serde_json::Value {
        let Some(win) = self.main_hwnd.and_then(native::window_rect) else {
            return serde_json::Value::Null;
        };
        let Some(shot) = native::capture_screen(win) else {
            return serde_json::json!({"error": "screen capture failed"});
        };
        if let Err(e) = shot.save(&path) {
            log::warn!("screen capture: {e}");
        }
        let host = match &self.video_host {
            Some(Ok(h)) if h.shown() => h.screen_rect(),
            _ => None,
        };
        // share of non-black pixels and mean brightness inside the picture
        let stats = host.map(|r| {
            let (mut lit, mut sum, mut n) = (0u64, 0u64, 0u64);
            for y in (r.y - win.y).max(0)..(r.y - win.y + r.h).min(win.h) {
                for x in (r.x - win.x).max(0)..(r.x - win.x + r.w).min(win.w) {
                    let p = shot.get_pixel(x as u32, y as u32).0;
                    let l = (p[0] as u64 * 3 + p[1] as u64 * 6 + p[2] as u64) / 10;
                    sum += l;
                    lit += (l > 24) as u64;
                    n += 1;
                }
            }
            serde_json::json!({
                "picture_px": [r.w, r.h],
                "lit_share": lit as f64 / n.max(1) as f64,
                "mean_luma": sum as f64 / n.max(1) as f64,
            })
        });
        serde_json::json!({
            "window_px": [win.w, win.h],
            "file": path.file_name().map(|f| f.to_string_lossy().into_owned()),
            "picture": stats,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_crop_ratio_preserves_subtitles_in_frame() {
        let frame = Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 640.0));
        let full = (0.0, 0.0, 1.0, 1.0);
        assert_eq!(native_crop_ratio(frame, full, &Aspect::default()), None);
        // Sub-pixel rounding difference does not trigger needless crop calls
        assert_eq!(
            native_crop_ratio(frame, (0.0, 0.001, 1.0, 0.999), &Aspect::default()),
            None
        );
        // Explicit crop preset forwards exact W:H
        let crop_21_9 = Aspect::new("crop", 21, 9);
        assert_eq!(
            native_crop_ratio(frame, (0.0, 0.12, 1.0, 0.88), &crop_21_9).as_deref(),
            Some("21:9")
        );
        // Auto + Fill reduces visible frame dimensions via GCD
        assert_eq!(
            native_crop_ratio(frame, (0.0, 0.1, 1.0, 0.9), &Aspect::default()).as_deref(),
            Some("2:1")
        );
    }
}

//! The look: always dark, whatever Windows' app theme is, in a "liquid
//! glass" style: floating translucent panels with thin light rims and soft
//! shadows, pill buttons, and over a video or photo a blurred, downscaled
//! copy of the picture behind each panel (see `Backdrop`).
//!
//! Real window blur (Mica/Acrylic) is not used: the wgpu DirectX 12 path
//! cannot be relied on to give a transparent window, so the blur is ours.
//!
//! egui keeps a dark AND a light style and follows the system theme. With
//! Windows set to light it drew near-white button fills under our light text
//! and Lucide icons, so toolbar buttons looked blank. `apply` pins the dark
//! theme and puts the same dark style in both slots.

use eframe::egui::{
    self, Color32, ColorImage, CornerRadius, Frame, Margin, Rect, Shadow, Stroke, TextureHandle,
    TextureOptions, Theme, ThemePreference, pos2, vec2,
};

pub const ACCENT: Color32 = Color32::from_rgb(56, 189, 248);

pub fn apply(ctx: &egui::Context) {
    let mut style = (*ctx.style_of(Theme::Dark)).clone();
    style.visuals = egui::Visuals::dark();
    style.visuals.panel_fill = Color32::from_rgb(14, 14, 18);
    style.visuals.window_fill = Color32::from_rgb(24, 24, 30);
    style.visuals.selection.bg_fill = ACCENT.gamma_multiply(0.45);
    style.visuals.window_corner_radius = CornerRadius::same(16);
    style.visuals.menu_corner_radius = CornerRadius::same(12);
    style.visuals.window_stroke = rim();
    style.visuals.window_shadow = shadow();
    style.visuals.popup_shadow = shadow();
    let w = &mut style.visuals.widgets;
    for (v, alpha) in [
        (&mut w.inactive, 14),
        (&mut w.hovered, 30),
        (&mut w.active, 44),
        (&mut w.open, 30),
    ] {
        v.corner_radius = CornerRadius::same(13); // pills at button height
        v.weak_bg_fill = Color32::from_white_alpha(alpha);
        v.bg_fill = Color32::from_white_alpha(alpha);
        v.bg_stroke = Stroke::new(1.0, Color32::from_white_alpha(alpha + 16));
    }
    style.spacing.button_padding = vec2(10.0, 4.0);
    ctx.set_style_of(Theme::Dark, style.clone());
    ctx.set_style_of(Theme::Light, style);
    ctx.set_theme(ThemePreference::Dark);
}

/// The thin light edge of glass.
pub fn rim() -> Stroke {
    Stroke::new(1.0, Color32::from_white_alpha(38))
}

pub fn shadow() -> Shadow {
    Shadow {
        offset: [0, 6],
        blur: 24,
        spread: 0,
        color: Color32::from_black_alpha(110),
    }
}

/// A floating glass panel (toolbar, control bar, toast, info chip). Draw the
/// backdrop first (`Backdrop::paint_behind`), then this tinted layer on top.
pub fn glass(radius: u8, margin: i8) -> Frame {
    Frame::new()
        .fill(Color32::from_rgba_unmultiplied(22, 22, 30, 150))
        .stroke(rim())
        .shadow(shadow())
        .corner_radius(radius)
        .inner_margin(Margin::same(margin))
}

/// The sidebar card: the same glass, more opaque (nothing moves behind it).
pub fn card() -> Frame {
    glass(16, 8).fill(Color32::from_rgba_unmultiplied(26, 26, 34, 225))
}

/// Downscale RGBA to at most `max_side` px and blur it: the frosted picture
/// shown behind glass panels. Cheap enough to redo every 0.15 s.
pub fn frost(width: usize, height: usize, rgba: &[u8], max_side: usize) -> ColorImage {
    let step = width.max(height).div_ceil(max_side).max(1);
    let (w, h) = (width.div_ceil(step).max(1), height.div_ceil(step).max(1));
    let mut px = vec![[0u32; 3]; w * h];
    // box-average each step x step block (point samples on a 4-px grid)
    for (i, out) in px.iter_mut().enumerate() {
        let (bx, by) = ((i % w) * step, (i / w) * step);
        let mut n = 0;
        for y in (by..(by + step).min(height)).step_by(4.min(step)) {
            for x in (bx..(bx + step).min(width)).step_by(4.min(step)) {
                let p = &rgba[(y * width + x) * 4..][..3];
                for c in 0..3 {
                    out[c] += p[c] as u32;
                }
                n += 1;
            }
        }
        out.iter_mut().for_each(|c| *c /= n.max(1));
    }
    // two passes of a 5-tap box blur each way
    for _ in 0..2 {
        for horizontal in [true, false] {
            let src = px.clone();
            for y in 0..h {
                for x in 0..w {
                    let mut sum = [0u32; 3];
                    for d in -2i32..=2 {
                        let (sx, sy) = if horizontal {
                            ((x as i32 + d).clamp(0, w as i32 - 1) as usize, y)
                        } else {
                            (x, (y as i32 + d).clamp(0, h as i32 - 1) as usize)
                        };
                        let p = src[sy * w + sx];
                        for c in 0..3 {
                            sum[c] += p[c];
                        }
                    }
                    px[y * w + x] = sum.map(|c| c / 5);
                }
            }
        }
    }
    let bytes: Vec<u8> = px
        .iter()
        .flat_map(|p| [p[0] as u8, p[1] as u8, p[2] as u8, 255])
        .collect();
    ColorImage::from_rgba_unmultiplied([w, h], &bytes)
}

/// The frosted copy of the current picture and where the picture is drawn.
#[derive(Default)]
pub struct Backdrop {
    tex: Option<TextureHandle>,
    /// the picture's rectangle on screen (set each frame by the media view)
    pub picture: Option<Rect>,
    pub updated_at: f64,
}

impl Backdrop {
    pub const REFRESH_S: f64 = 0.15;

    pub fn set(&mut self, ctx: &egui::Context, img: ColorImage, now: f64) {
        match &mut self.tex {
            Some(t) if t.size() == img.size => t.set_partial([0, 0], img, TextureOptions::LINEAR),
            Some(t) => t.set(img, TextureOptions::LINEAR),
            None => self.tex = Some(ctx.load_texture("backdrop", img, TextureOptions::LINEAR)),
        }
        self.updated_at = now;
    }

    pub fn clear(&mut self) {
        self.tex = None;
        self.picture = None;
    }

    /// The part of the frosted picture that lies under `panel`.
    pub fn shape_behind(&self, panel: Rect, radius: u8) -> Option<egui::Shape> {
        let (tex, pic) = (self.tex.as_ref()?, self.picture?);
        // an inset keeps the square texture inside the panel's rounded corners
        let under = panel.shrink(radius as f32 * 0.3).intersect(pic);
        if !under.is_positive() {
            return None;
        }
        let uv = |p: egui::Pos2| {
            pos2(
                (p.x - pic.min.x) / pic.width(),
                (p.y - pic.min.y) / pic.height(),
            )
        };
        Some(egui::Shape::image(
            tex.id(),
            under,
            Rect::from_min_max(uv(under.min), uv(under.max)),
            Color32::from_white_alpha(235),
        ))
    }

    /// Show `content` in a glass panel with the frosted picture behind it.
    pub fn glass_panel<R>(
        &self,
        ui: &mut egui::Ui,
        radius: u8,
        margin: i8,
        content: impl FnOnce(&mut egui::Ui) -> R,
    ) -> egui::InnerResponse<R> {
        let slot = ui.painter().add(egui::Shape::Noop);
        let r = glass(radius, margin).show(ui, content);
        if let Some(shape) = self.shape_behind(r.response.rect, radius) {
            ui.painter().set(slot, shape);
        }
        r
    }
}

/// The fill an idle button gets right now (the GUI smoke report checks it).
pub fn button_fill(ctx: &egui::Context) -> Color32 {
    ctx.global_style().visuals.widgets.inactive.weak_bg_fill
}

/// Dark style in use (false = the blank-button bug is back).
pub fn is_dark(ctx: &egui::Context) -> bool {
    let fill = button_fill(ctx);
    ctx.global_style().visuals.dark_mode && fill.r().max(fill.g()).max(fill.b()) < 128
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stays_dark_when_the_system_theme_is_light() {
        let ctx = egui::Context::default();
        apply(&ctx);
        for system in [Theme::Light, Theme::Dark] {
            let input = egui::RawInput {
                system_theme: Some(system),
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |_ui| {});
            out.textures_delta.clear(); // no renderer here to take the font atlas
            assert_eq!(ctx.theme(), Theme::Dark, "system theme {system:?}");
            assert!(is_dark(&ctx), "button fill {:?}", button_fill(&ctx));
        }
        // glass buttons are translucent white over dark, still dark overall
        assert!(button_fill(&ctx).a() < 64);
        // the bug's condition: egui's own light style has bright button fills
        let light = egui::Visuals::light().widgets.inactive.weak_bg_fill;
        assert!(light.r() > 200, "{light:?}");
    }

    #[test]
    fn frost_downscales_and_blurs() {
        // 400x200: left half black, right half white
        let (w, h) = (400, 200);
        let rgba: Vec<u8> = (0..w * h)
            .flat_map(|i| {
                let v = if i % w < w / 2 { 0 } else { 255 };
                [v, v, v, 255]
            })
            .collect();
        let img = frost(w, h, &rgba, 64);
        assert!(img.size[0] <= 64 && img.size[1] <= 64, "{:?}", img.size);
        let row: Vec<u8> = (0..img.size[0])
            .map(|x| img[(x, img.size[1] / 2)].r())
            .collect();
        assert!(row[0] < 10 && *row.last().unwrap() > 245, "{row:?}");
        // the edge is soft: some values strictly between black and white
        assert!(row.iter().any(|v| (40..215).contains(v)), "{row:?}");
        assert!(img.pixels.iter().all(|p| p.a() == 255));
        let tiny = frost(1, 1, &[9, 8, 7, 255], 64);
        assert_eq!(tiny.size, [1, 1]);
    }
}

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
    self, Align2, Color32, ColorImage, CornerRadius, FontId, Frame, Margin, Rect, Response, Sense,
    Shadow, Stroke, TextureHandle, TextureOptions, Theme, ThemePreference, Ui, pos2, vec2,
};

pub const ACCENT: Color32 = Color32::from_rgb(56, 189, 248);
/// Text and icons of a control that is on (loop, fill, a fit mode).
pub const ACCENT_TEXT: Color32 = Color32::from_rgb(186, 230, 253);
/// Corner radius of buttons; panels use button + margin (concentric corners).
pub const BUTTON_RADIUS: u8 = 10;

pub fn apply(ctx: &egui::Context) {
    let mut style = (*ctx.style_of(Theme::Dark)).clone();
    style.visuals = egui::Visuals::dark();
    style.visuals.panel_fill = Color32::from_rgb(14, 14, 18);
    // menus, tooltips and dialogs: dark glass, like the bar
    style.visuals.window_fill = Color32::from_rgba_unmultiplied(24, 24, 32, 244);
    style.visuals.selection.bg_fill = Color32::from_rgba_unmultiplied(56, 189, 248, 56);
    style.visuals.selection.stroke = Stroke::new(1.0, ACCENT_TEXT);
    style.visuals.window_corner_radius = CornerRadius::same(16);
    style.visuals.menu_corner_radius = CornerRadius::same(14);
    style.visuals.slider_trailing_fill = true;
    style.visuals.handle_shape = egui::style::HandleShape::Circle;
    style.visuals.window_stroke = rim();
    style.visuals.window_shadow = shadow();
    style.visuals.popup_shadow = shadow();
    let w = &mut style.visuals.widgets;
    for (v, alpha) in [
        (&mut w.inactive, 12),
        (&mut w.hovered, 26),
        (&mut w.active, 40),
        (&mut w.open, 26),
    ] {
        v.corner_radius = CornerRadius::same(BUTTON_RADIUS);
        v.weak_bg_fill = Color32::from_white_alpha(alpha);
        v.bg_fill = Color32::from_white_alpha(alpha);
        v.bg_stroke = Stroke::new(1.0, Color32::from_white_alpha(alpha + 8));
        v.expansion = 0.0; // hover changes the fill, not the size (no jitter)
    }
    style.spacing.button_padding = vec2(10.0, 5.0);
    style.spacing.menu_margin = Margin::same(6);
    style.spacing.interact_size.y = 26.0;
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
        offset: [0, 8],
        blur: 28,
        spread: 0,
        color: Color32::from_black_alpha(120),
    }
}

/// Icon buttons inside a glass panel: no fill or rim at rest (the panel is
/// the frame), a soft light fill under the pointer and while pressed.
pub fn quiet_buttons(ui: &mut Ui) {
    let w = &mut ui.visuals_mut().widgets;
    for (v, alpha) in [
        (&mut w.inactive, 0),
        (&mut w.hovered, 24),
        (&mut w.active, 40),
        (&mut w.open, 24),
    ] {
        v.weak_bg_fill = Color32::from_white_alpha(alpha);
        v.bg_stroke = Stroke::NONE;
    }
}

/// A thin glass slider (seek bar, volume): a 4 px rail, the part before the
/// thumb in the accent colour, a white thumb that grows under the pointer.
/// `changed()` while pressed or dragged, `drag_stopped()` on release.
pub fn slider(ui: &mut Ui, value: &mut f32, max: f32, width: f32, name: &str) -> Response {
    let (rect, mut resp) = ui.allocate_exact_size(vec2(width, 22.0), Sense::click_and_drag());
    if let Some(p) = resp.interact_pointer_pos() {
        let v = ((p.x - rect.left()) / rect.width()).clamp(0.0, 1.0) * max;
        if v != *value {
            *value = v;
            resp.mark_changed();
        }
    }
    let t = if max > 0.0 {
        (*value / max).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let hot = resp.hovered() || resp.dragged() || resp.is_pointer_button_down_on();
    let rail_h = if hot { 6.0 } else { 4.0 };
    let rail = Rect::from_center_size(rect.center(), vec2(rect.width(), rail_h));
    let x = rail.left() + t * rail.width();
    let p = ui.painter();
    p.rect_filled(
        rail,
        rail_h / 2.0,
        Color32::from_white_alpha(if hot { 64 } else { 42 }),
    );
    p.rect_filled(
        Rect::from_min_max(rail.min, pos2(x, rail.max.y)),
        rail_h / 2.0,
        ACCENT,
    );
    let r = if hot { 7.5 } else { 5.0 };
    let c = pos2(x, rect.center().y);
    if hot {
        p.circle_filled(c, r + 3.5, ACCENT.gamma_multiply(0.32));
    }
    p.circle_filled(c + vec2(0.0, 1.0), r + 1.5, Color32::from_black_alpha(70));
    p.circle_filled(c, r, Color32::WHITE);
    resp.widget_info(|| egui::WidgetInfo::slider(true, *value as f64, name));
    resp
}

/// A time like "0:41:49 / 2:52:35" in the UI font with every digit in a
/// cell of the same width (tabular figures: the label never jitters while
/// it counts), the elapsed part bright and the length dimmer.
pub fn timecode(ui: &mut Ui, text: &str, size: f32) -> Response {
    let font = FontId::proportional(size);
    let digit_w = ui.fonts_mut(|f| {
        ('0'..='9')
            .chain('۰'..='۹')
            .map(|c| f.glyph_width(&font, c))
            .fold(0.0, f32::max)
    });
    let ctx = ui.ctx().clone();
    let width_of = |c: char| {
        if c.is_numeric() {
            digit_w
        } else {
            ctx.fonts_mut(|f| f.glyph_width(&font, c))
        }
    };
    let total: f32 = text.chars().map(width_of).sum();
    let h = ui.fonts_mut(|f| f.row_height(&font));
    let (rect, resp) = ui.allocate_exact_size(vec2(total, h), Sense::hover());
    let split = text.find('/').unwrap_or(text.len());
    let mut x = rect.left();
    for (i, c) in text.char_indices() {
        let w = width_of(c);
        let color = if i < split {
            Color32::from_gray(236)
        } else {
            Color32::from_gray(150)
        };
        ui.painter().text(
            pos2(x + w / 2.0, rect.center().y),
            Align2::CENTER_CENTER,
            c,
            font.clone(),
            color,
        );
        x += w;
    }
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, text));
    resp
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
    glass(18, 8).fill(Color32::from_rgba_unmultiplied(26, 26, 34, 225))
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

    /// The part of the frosted picture that lies under `panel`, with the
    /// panel's own rounded corners when the picture covers the whole panel
    /// (no square image poking out of the corners, no unfrosted inner band).
    pub fn shape_behind(&self, panel: Rect, radius: u8) -> Option<egui::Shape> {
        let (tex, pic) = (self.tex.as_ref()?, self.picture?);
        let under = panel.intersect(pic);
        if !under.is_positive() {
            return None;
        }
        let uv = |p: egui::Pos2| {
            pos2(
                (p.x - pic.min.x) / pic.width(),
                (p.y - pic.min.y) / pic.height(),
            )
        };
        // part of the panel hangs over the letterbox: square corners there
        let corners = if under == panel { radius } else { 0 };
        let tint = Color32::from_white_alpha(235);
        Some(
            egui::epaint::RectShape::filled(under, corners, tint)
                .with_texture(tex.id(), Rect::from_min_max(uv(under.min), uv(under.max)))
                .into(),
        )
    }

    /// Show `content` in a glass panel with the frosted picture behind it.
    pub fn glass_panel<R>(
        &self,
        ui: &mut egui::Ui,
        radius: u8,
        margin: i8,
        content: impl FnOnce(&mut egui::Ui) -> R,
    ) -> egui::InnerResponse<R> {
        self.glass_panel_over(ui, radius, margin, false, content)
    }

    /// Like `glass_panel`, using a richer elevated dark-slate surface when
    /// `solid_fallback` is true (native video mode, where no frosted backdrop
    /// exists behind the panel).
    pub fn glass_panel_over<R>(
        &self,
        ui: &mut egui::Ui,
        radius: u8,
        margin: i8,
        solid_fallback: bool,
        content: impl FnOnce(&mut egui::Ui) -> R,
    ) -> egui::InnerResponse<R> {
        let slot = ui.painter().add(egui::Shape::Noop);
        let mut frame = glass(radius, margin);
        if solid_fallback {
            frame = frame
                .fill(Color32::from_rgba_unmultiplied(24, 27, 36, 236))
                .stroke(Stroke::new(1.0, Color32::from_white_alpha(48)));
        }
        let r = frame.show(ui, content);
        if !solid_fallback
            && let Some(shape) = self.shape_behind(r.response.rect, radius)
        {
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

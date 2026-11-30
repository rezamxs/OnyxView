//! The look: always dark, whatever Windows' app theme is.
//!
//! egui keeps a dark AND a light style and follows the system theme. With
//! Windows set to light it drew near-white button fills under our light text
//! and Lucide icons, so toolbar buttons looked blank. `apply` pins the dark
//! theme and puts the same dark style in both slots.

use eframe::egui::{self, Color32, Theme, ThemePreference};

pub const ACCENT: Color32 = Color32::from_rgb(56, 189, 248);

pub fn apply(ctx: &egui::Context) {
    let mut style = (*ctx.style_of(Theme::Dark)).clone();
    style.visuals = egui::Visuals::dark();
    style.visuals.panel_fill = Color32::from_rgb(14, 14, 18);
    style.visuals.window_fill = Color32::from_rgb(24, 24, 30);
    style.visuals.selection.bg_fill = ACCENT.gamma_multiply(0.45);
    ctx.set_style_of(Theme::Dark, style.clone());
    ctx.set_style_of(Theme::Light, style);
    ctx.set_theme(ThemePreference::Dark);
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
        // the bug's condition: egui's own light style has bright button fills
        let light = egui::Visuals::light().widgets.inactive.weak_bg_fill;
        assert!(light.r() > 200, "{light:?}");
    }
}

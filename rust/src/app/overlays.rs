//! Toast, info chip and fullscreen handling.

use super::*;

impl OnyxApp {
    pub(super) fn overlays(&mut self, ctx: &egui::Context, area: Rect) {
        let lang = self.prefs.lang;
        let native = self.native_video();
        let fade = !native;
        let bd = &self.backdrop;
        let top = area.min.y + 16.0;
        if let Some((msg, _)) = &self.toast {
            let job = bidi::job(msg, FontId::proportional(14.0), Color32::WHITE);
            egui::Area::new(egui::Id::unique("toast"))
                .order(egui::Order::Tooltip)
                .fade_in(fade)
                .fixed_pos(pos2(area.center().x, top))
                .pivot(Align2::CENTER_TOP)
                .show(ctx, |ui| {
                    bd.glass_panel_over(ui, 18, 10, native, |ui| {
                        ui.label(job);
                    });
                });
        }
        if self.info_chip
            && let Some(i) = self.index
        {
            let mut parts = vec![format!("{} / {}", i + 1, self.playlist.len())];
            match &self.view {
                View::Image { size, .. } | View::Anim { size, .. } => {
                    parts.push(format!("{}×{}", size[0], size[1]))
                }
                View::Media { kind: Kind::Video } => {
                    if let Some(Ok(e)) = &self.engine {
                        let (w, h) = e.source_size();
                        if w > 0 {
                            parts.push(format!("{w}×{h}"));
                        }
                    }
                    if self.prefs.aspect.active() {
                        parts.push(self.prefs.aspect.label());
                    }
                }
                _ => {}
            }
            if let Some(len) = self.current_file_size {
                parts.push(logic::format_bytes(len as i64));
            }
            let text = digits(lang, &parts.join(" · "));
            egui::Area::new(egui::Id::unique("info"))
                .order(egui::Order::Foreground)
                .fade_in(fade)
                .fixed_pos(pos2(area.min.x + 12.0, top))
                .show(ctx, |ui| {
                    bd.glass_panel_over(ui, 14, 8, native, |ui| {
                        ui.label(bidi::job(
                            &text,
                            FontId::proportional(13.0),
                            Color32::from_gray(230),
                        ));
                    });
                });
        }
    }

    pub(super) fn toast(&mut self, msg: String) {
        let now = self.ctx.input(|i| i.time);
        self.toast = Some((msg, now + TOAST_S));
    }

    pub(super) fn toggle_fullscreen(&mut self, ctx: &egui::Context) {
        if self.fullscreen {
            self.exit_fullscreen();
        } else {
            self.fullscreen = true;
            ctx.send_viewport_cmd(ViewportCommand::Fullscreen(true));
        }
    }

    pub(super) fn exit_fullscreen(&mut self) {
        self.fullscreen = false;
        self.auto_fs = false; // a manual exit cancels auto-fullscreen until the next file
        self.ctx
            .send_viewport_cmd(ViewportCommand::Fullscreen(false));
    }

    /// Settings: hardware decoding and light mode (applied to the next file).
    pub(super) fn settings_window(&mut self, ctx: &egui::Context) {
        if !self.settings_open {
            return;
        }
        let mut open = true;
        egui::Window::new(self.text(self.t("settings"), 15.0, Color32::WHITE))
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .open(&mut open)
            .show(ctx, |ui| {
                let hw = self.text(self.t("hwDecode"), 14.0, Color32::WHITE);
                ui.checkbox(&mut self.prefs.hw_decode, hw);
                let in_app = self.text(self.t("videoInApp"), 14.0, Color32::WHITE);
                if ui.checkbox(&mut self.prefs.video_in_app, in_app).changed()
                    && self.kind() == Some(Kind::Video)
                    && self.media_active
                {
                    self.reopen(|_| {}); // the other output, same spot
                }
                ui.add_space(6.0);
                ui.label(self.text(self.t("lightMode"), 14.0, Color32::WHITE));
                ui.horizontal(|ui| {
                    for (v, key) in [
                        (LightPref::Auto, "lightAuto"),
                        (LightPref::Always, "lightAlways"),
                        (LightPref::Off, "lightOff"),
                    ] {
                        let label = self.text(self.t(key), 14.0, Color32::WHITE);
                        ui.radio_value(&mut self.prefs.light, v, label);
                    }
                });
                ui.add_space(6.0);
                if ui
                    .button(self.text(self.t("close"), 14.0, Color32::WHITE))
                    .clicked()
                {
                    self.settings_open = false;
                }
            });
        if !open {
            self.settings_open = false;
        }
    }
}

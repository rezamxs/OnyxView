//! The top toolbar and the open dialogs.

use super::*;

impl OnyxApp {
    pub(super) fn toolbar(&mut self, ui: &mut Ui, ctx: &egui::Context) {
        let fa = self.prefs.lang == Lang::Fa;
        let layout = if fa {
            Layout::right_to_left(Align::Center)
        } else {
            Layout::left_to_right(Align::Center)
        };
        let c = logic::controls_for_kind(self.kind().map_or("video", Kind::as_str));
        ui.allocate_ui_with_layout(vec2(ui.available_width(), 28.0), layout, |ui| {
            let btn = |ui: &mut Ui, app: &Self, label: &'static str, tip: &'static str| {
                ui.button(app.text(app.t(label), 14.0, Color32::from_gray(228)))
                    .on_hover_text(app.text(app.t(tip), 13.0, Color32::WHITE))
            };
            if fa && btn(ui, self, "tbFiles", "playlist").clicked() {
                self.prefs.show_sidebar = !self.prefs.show_sidebar;
            }
            if !fa {
                if btn(ui, self, "tbOpen", "openFile").clicked() {
                    self.open_files_dialog();
                }
                if btn(ui, self, "tbFolder", "openFolder").clicked() {
                    self.open_folder_dialog();
                }
                ui.separator();
            }
            if c.zoom {
                if btn(ui, self, "tbZoomOut", "zoomOut").clicked() {
                    self.zoom_step(1.0 / 1.25);
                }
                if btn(ui, self, "tbFit", "zoomFit").clicked() {
                    self.set_fit(Fit::Window);
                }
                if btn(ui, self, "tbZoomIn", "zoomIn").clicked() {
                    self.zoom_step(1.25);
                }
                let pct = digits(
                    self.prefs.lang,
                    &format!("{}%", (self.zoom * 100.0).round() as i32),
                );
                ui.label(self.text(&pct, 13.0, Color32::from_gray(200)));
                if btn(ui, self, "tbFitWidth", "fitWidth").clicked() {
                    self.set_fit(Fit::Width);
                }
                if btn(ui, self, "tb1to1", "fit100").clicked() {
                    self.set_fit(Fit::Actual);
                }
            }
            if c.rotate && btn(ui, self, "tbRotate", "rotate").clicked() {
                self.rotation = (self.rotation + 90) % 360;
                self.pan = Vec2::ZERO;
            }
            ui.separator();
            if fa {
                if btn(ui, self, "tbOpen", "openFile").clicked() {
                    self.open_files_dialog();
                }
                if btn(ui, self, "tbFolder", "openFolder").clicked() {
                    self.open_folder_dialog();
                }
            } else if btn(ui, self, "tbFiles", "playlist").clicked() {
                self.prefs.show_sidebar = !self.prefs.show_sidebar;
            }
            ui.separator();
            let bar = ui.selectable_label(
                self.prefs.show_bar,
                self.text(self.t("tbBar"), 14.0, Color32::from_gray(228)),
            );
            if bar
                .on_hover_text(self.text(self.t("bottomBar"), 13.0, Color32::WHITE))
                .clicked()
            {
                self.prefs.show_bar = !self.prefs.show_bar;
            }
            let ah = ui.selectable_label(
                self.prefs.auto_hide,
                self.text(self.t("tbAutoHide"), 14.0, Color32::from_gray(228)),
            );
            if ah
                .on_hover_text(self.text(self.t("autoHide"), 13.0, Color32::WHITE))
                .clicked()
            {
                self.prefs.auto_hide = !self.prefs.auto_hide;
            }
            if btn(ui, self, "tbSettings", "settings").clicked() {
                self.settings_open = !self.settings_open;
            }
            if ui
                .button(self.text(self.t("language"), 14.0, Color32::from_gray(228)))
                .clicked()
            {
                self.prefs.lang = if fa { Lang::En } else { Lang::Fa };
                self.update_title(ctx);
            }
        });
    }

    pub(super) fn open_files_dialog(&mut self) {
        let mut exts: Vec<&str> = Vec::new();
        for list in [
            playlist::VIDEO_EXTS,
            playlist::AUDIO_EXTS,
            playlist::IMAGE_EXTS,
            playlist::ANIMATED_EXTS,
        ] {
            exts.extend_from_slice(list);
        }
        if let Some(files) = rfd::FileDialog::new()
            .set_title(self.t("openFile"))
            .add_filter("Media", &exts)
            .add_filter("All files", &["*"])
            .pick_files()
        {
            let paths: Vec<String> = files
                .iter()
                .map(|p| p.to_string_lossy().into_owned())
                .collect();
            self.open_paths(&paths);
        }
    }

    pub(super) fn open_folder_dialog(&mut self) {
        if let Some(dir) = rfd::FileDialog::new()
            .set_title(self.t("openFolder"))
            .pick_folder()
        {
            self.open_paths(&[dir.to_string_lossy().into_owned()]);
        }
    }
}

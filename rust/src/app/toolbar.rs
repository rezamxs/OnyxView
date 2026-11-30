//! The top toolbar and the open dialogs.

use super::*;

impl OnyxApp {
    /// The floating glass toolbar at the top of the picture: icon + label
    /// buttons, icons only when the window is narrower than ~980 px.
    /// Persian runs right to left.
    pub(super) fn toolbar(&mut self, ctx: &egui::Context, area: Rect) -> Rect {
        let bd = std::mem::take(&mut self.backdrop);
        let r = egui::Area::new(egui::Id::unique("toolbar"))
            .order(egui::Order::Foreground)
            .fixed_pos(pos2(area.center().x, area.min.y + 10.0))
            .pivot(Align2::CENTER_TOP)
            .show(ctx, |ui| {
                bd.glass_panel(ui, 20, 6, |ui| self.toolbar_buttons(ui, ctx, area.width()));
            });
        self.backdrop = bd;
        r.response.rect
    }

    fn toolbar_buttons(&mut self, ui: &mut Ui, ctx: &egui::Context, width: f32) {
        let fa = self.prefs.lang == Lang::Fa;
        let labels = width >= 980.0;
        let layout = if fa {
            Layout::right_to_left(Align::Center)
        } else {
            Layout::left_to_right(Align::Center)
        };
        let c = logic::controls_for_kind(self.kind().map_or("video", Kind::as_str));
        ui.with_layout(layout, |ui| {
            // one pill: icon (+ label when wide), the tooltip and the
            // accessible name are the full description either way
            let pill = |ui: &mut Ui,
                        app: &Self,
                        icon: &str,
                        label: &'static str,
                        tip: &'static str,
                        on: Option<bool>| {
                let img = app.icons.image(icon, 18.0);
                let text = app.text(app.t(label), 14.0, Color32::from_gray(228));
                let b = match img {
                    Some(img) if labels => egui::Button::image_and_text(img, text),
                    Some(img) => egui::Button::image(img),
                    None => egui::Button::new(text),
                };
                let r = ui.add(b.selected(on.unwrap_or(false)));
                let name = format!(
                    "{} ({})",
                    tr(app.prefs.lang, label),
                    tr(app.prefs.lang, tip)
                );
                r.widget_info(|| match on {
                    Some(on) => egui::WidgetInfo::selected(egui::Role::Button, true, on, &name),
                    None => egui::WidgetInfo::labeled(egui::Role::Button, true, &name),
                });
                r.on_hover_text(app.text(app.t(tip), 13.0, Color32::WHITE))
            };
            if pill(ui, self, "folder-open", "tbOpen", "openFile", None).clicked() {
                self.open_files_dialog();
            }
            if pill(ui, self, "folder", "tbFolder", "openFolder", None).clicked() {
                self.open_folder_dialog();
            }
            if pill(
                ui,
                self,
                "list",
                "tbFiles",
                "playlist",
                Some(self.prefs.show_sidebar),
            )
            .clicked()
            {
                self.prefs.show_sidebar = !self.prefs.show_sidebar;
            }
            if c.zoom {
                ui.separator();
                if pill(ui, self, "zoom-out", "tbZoomOut", "zoomOut", None).clicked() {
                    self.zoom_step(1.0 / 1.25);
                }
                let pct = digits(
                    self.prefs.lang,
                    &format!("{}%", (self.zoom * 100.0).round() as i32),
                );
                ui.label(self.text(&pct, 13.0, Color32::from_gray(200)));
                if pill(ui, self, "zoom-in", "tbZoomIn", "zoomIn", None).clicked() {
                    self.zoom_step(1.25);
                }
                if pill(
                    ui,
                    self,
                    "fit",
                    "tbFit",
                    "zoomFit",
                    Some(self.fit == Fit::Window),
                )
                .clicked()
                {
                    self.set_fit(Fit::Window);
                }
                if pill(
                    ui,
                    self,
                    "move-horizontal",
                    "tbFitWidth",
                    "fitWidth",
                    Some(self.fit == Fit::Width),
                )
                .clicked()
                {
                    self.set_fit(Fit::Width);
                }
                if pill(
                    ui,
                    self,
                    "scan",
                    "tb1to1",
                    "fit100",
                    Some(self.fit == Fit::Actual),
                )
                .clicked()
                {
                    self.set_fit(Fit::Actual);
                }
            }
            if c.rotate && pill(ui, self, "rotate-ccw", "tbRotate", "rotate", None).clicked() {
                self.rotation = (self.rotation + 90) % 360;
                self.pan = Vec2::ZERO;
            }
            ui.separator();
            if pill(
                ui,
                self,
                "panel-bottom",
                "tbBar",
                "bottomBar",
                Some(self.prefs.show_bar),
            )
            .clicked()
            {
                self.prefs.show_bar = !self.prefs.show_bar;
            }
            if pill(
                ui,
                self,
                "eye-off",
                "tbAutoHide",
                "autoHide",
                Some(self.prefs.auto_hide),
            )
            .clicked()
            {
                self.prefs.auto_hide = !self.prefs.auto_hide;
            }
            if pill(
                ui,
                self,
                "settings",
                "tbSettings",
                "settings",
                Some(self.settings_open),
            )
            .clicked()
            {
                self.settings_open = !self.settings_open;
            }
            if pill(ui, self, "languages", "language", "language", None).clicked() {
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

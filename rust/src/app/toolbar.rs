//! The top toolbar and the open dialogs.

use super::*;

/// A toolbar button: (icon, label key, tooltip key, toggled state).
type Pill = (&'static str, &'static str, &'static str, Option<bool>);

impl OnyxApp {
    /// The floating glass toolbar at the top of the picture: icon + label
    /// buttons, icons only when the window is narrower than ~980 px.
    /// Persian runs right to left. When even the icons do not fit (a narrow
    /// window, the sidebar open) the row scrolls sideways, starting at the
    /// reading start (left in English, right in Persian).
    pub(super) fn toolbar(&mut self, ctx: &egui::Context, area: Rect) -> Rect {
        let bd = std::mem::take(&mut self.backdrop);
        let fa = self.prefs.lang == Lang::Fa;
        let r = egui::Area::new(egui::Id::unique("toolbar"))
            .order(egui::Order::Foreground)
            .fixed_pos(pos2(area.center().x, area.min.y + 10.0))
            .pivot(Align2::CENTER_TOP)
            .show(ctx, |ui| {
                bd.glass_panel(ui, 20, 6, |ui| {
                    egui::ScrollArea::horizontal()
                        .id_salt(fa) // a fresh scroll position per direction
                        .max_width((area.width() - 32.0).max(48.0))
                        .stick_to_right(fa)
                        .show(ui, |ui| {
                            ui.horizontal(|ui| self.toolbar_buttons(ui, ctx, area.width()))
                        });
                });
            });
        self.backdrop = bd;
        r.response.rect
    }

    fn toolbar_buttons(&mut self, ui: &mut Ui, ctx: &egui::Context, width: f32) {
        let fa = self.prefs.lang == Lang::Fa;
        let labels = width >= 980.0;
        let c = logic::controls_for_kind(self.kind().map_or("video", Kind::as_str));
        // (icon, label, tooltip, toggled) in reading order; None = separator.
        // Persian is drawn in reverse so it reads right to left.
        let mut items: Vec<Option<Pill>> = vec![
            Some(("folder-open", "tbOpen", "openFile", None)),
            Some(("folder", "tbFolder", "openFolder", None)),
            Some(("list", "tbFiles", "playlist", Some(self.prefs.show_sidebar))),
        ];
        if c.zoom {
            items.extend([
                None,
                Some(("zoom-out", "tbZoomOut", "zoomOut", None)),
                Some(("", "", "", None)), // the zoom percentage
                Some(("zoom-in", "tbZoomIn", "zoomIn", None)),
                Some(("fit", "tbFit", "zoomFit", Some(self.fit == Fit::Window))),
                Some((
                    "move-horizontal",
                    "tbFitWidth",
                    "fitWidth",
                    Some(self.fit == Fit::Width),
                )),
                Some(("scan", "tb1to1", "fit100", Some(self.fit == Fit::Actual))),
            ]);
        }
        if c.rotate {
            items.push(Some(("rotate-ccw", "tbRotate", "rotate", None)));
        }
        items.extend([
            None,
            Some((
                "panel-bottom",
                "tbBar",
                "bottomBar",
                Some(self.prefs.show_bar),
            )),
            Some((
                "eye-off",
                "tbAutoHide",
                "autoHide",
                Some(self.prefs.auto_hide),
            )),
            Some((
                "settings",
                "tbSettings",
                "settings",
                Some(self.settings_open),
            )),
            Some(("languages", "language", "language", None)),
        ]);
        if fa {
            items.reverse();
        }
        let mut clicked = None;
        for item in items {
            let Some((icon, label, tip, on)) = item else {
                ui.separator();
                continue;
            };
            if icon.is_empty() {
                let pct = digits(
                    self.prefs.lang,
                    &format!("{}%", (self.zoom * 100.0).round() as i32),
                );
                ui.label(self.text(&pct, 13.0, Color32::from_gray(200)));
                continue;
            }
            // one pill: icon (+ label when wide), the tooltip and the
            // accessible name are the full description either way
            let img = self.icons.image(icon, 18.0);
            let text = self.text(self.t(label), 14.0, Color32::from_gray(228));
            let b = match img {
                Some(img) if labels => egui::Button::image_and_text(img, text),
                Some(img) => egui::Button::image(img),
                None => egui::Button::new(text),
            };
            let r = ui.add(b.selected(on.unwrap_or(false)));
            let name = format!(
                "{} ({})",
                tr(self.prefs.lang, label),
                tr(self.prefs.lang, tip)
            );
            r.widget_info(|| match on {
                Some(on) => egui::WidgetInfo::selected(egui::Role::Button, true, on, &name),
                None => egui::WidgetInfo::labeled(egui::Role::Button, true, &name),
            });
            if r.on_hover_text(self.text(self.t(tip), 13.0, Color32::WHITE))
                .clicked()
            {
                clicked = Some(icon);
            }
        }
        match clicked {
            Some("folder-open") => self.open_files_dialog(),
            Some("folder") => self.open_folder_dialog(),
            Some("list") => self.prefs.show_sidebar = !self.prefs.show_sidebar,
            Some("zoom-out") => self.zoom_step(1.0 / 1.25),
            Some("zoom-in") => self.zoom_step(1.25),
            Some("fit") => self.set_fit(Fit::Window),
            Some("move-horizontal") => self.set_fit(Fit::Width),
            Some("scan") => self.set_fit(Fit::Actual),
            Some("rotate-ccw") => {
                self.rotation = (self.rotation + 90) % 360;
                self.pan = Vec2::ZERO;
            }
            Some("panel-bottom") => self.prefs.show_bar = !self.prefs.show_bar,
            Some("eye-off") => self.prefs.auto_hide = !self.prefs.auto_hide,
            Some("settings") => self.settings_open = !self.settings_open,
            Some("languages") => {
                self.prefs.lang = if fa { Lang::En } else { Lang::Fa };
                self.update_title(ctx);
            }
            _ => {}
        }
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
            self.open_paths(&files);
        }
    }

    pub(super) fn open_folder_dialog(&mut self) {
        if let Some(dir) = rfd::FileDialog::new()
            .set_title(self.t("openFolder"))
            .pick_folder()
        {
            self.open_paths(&[dir]);
        }
    }
}

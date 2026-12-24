//! The picture: photos, GIFs, video frames, and the aspect menu.

use super::*;

impl OnyxApp {
    pub(super) fn media_area(&mut self, ui: &mut Ui, ctx: &egui::Context, now: f64) {
        let area = ui.available_rect_before_wrap();
        let resp = ui.allocate_rect(area, Sense::click_and_drag());
        if resp.clicked() || resp.secondary_clicked() || resp.drag_started() {
            self.sidebar_focus = false;
        }
        let painter = ui.painter_at(area);
        let hover = resp.hovered();
        self.backdrop.picture = None;
        match &self.view {
            View::Welcome => {
                let g = painter.layout_job(bidi::job(
                    self.t("welcome"),
                    FontId::proportional(18.0),
                    Color32::from_gray(170),
                ));
                painter.galley(area.center() - g.size() / 2.0, g, Color32::WHITE);
            }
            View::Loading => {}
            View::Error(name) => {
                let msg = format!("⚠\n{}", self.t("cantPlay").replace("{name}", name));
                let g = painter.layout_job(bidi::job(
                    &msg,
                    FontId::proportional(18.0),
                    Color32::from_rgb(250, 190, 90),
                ));
                painter.galley(area.center() - g.size() / 2.0, g, Color32::WHITE);
            }
            View::Media { kind: Kind::Audio } => {
                let name = self
                    .index
                    .map(|i| playlist_name(&self.playlist[i]))
                    .unwrap_or_default();
                if let Some(img) = self.icons.image("music", 64.0) {
                    img.paint_at(
                        ui,
                        Rect::from_center_size(area.center() - vec2(0.0, 30.0), vec2(64.0, 64.0)),
                    );
                }
                let g = painter.layout_job(bidi::job(
                    &name,
                    FontId::proportional(16.0),
                    Color32::from_gray(220),
                ));
                painter.galley(
                    area.center() + vec2(-g.size().x / 2.0, 20.0),
                    g,
                    Color32::WHITE,
                );
            }
            View::Media { .. } if self.native_video() => {
                // libVLC draws the picture into its own window over this
                // area (sync_video_window); black like its letterbox bars
                painter.rect_filled(area, 0.0, Color32::BLACK);
                self.place_native(area);
            }
            View::Media { .. } => {
                if let Some(tex) = &self.video_tex
                    && self.video_size[0] > 0
                    && self.video_aspect.0 > 0
                {
                    let (d, uv) = aspect::video_geometry(
                        (area.min.x, area.min.y, area.width(), area.height()),
                        self.video_aspect.0 as f32,
                        self.video_aspect.1 as f32,
                        &self.prefs.aspect,
                        self.prefs.video_fill,
                    );
                    let shown = Rect::from_min_size(pos2(d.0, d.1), vec2(d.2, d.3));
                    self.backdrop.picture = Some(shown);
                    painter.image(
                        tex.id(),
                        shown,
                        Rect::from_min_max(pos2(uv.0, uv.1), pos2(uv.2, uv.3)),
                        Color32::WHITE,
                    );
                }
            }
            View::Image { tex, size } => {
                let (id, size) = (tex.id(), *size);
                self.draw_photo(ui, &resp, area, id, size);
            }
            View::Anim {
                frames, size, idx, ..
            } => {
                let (id, size) = (frames[*idx].0.id(), *size);
                self.draw_photo(ui, &resp, area, id, size);
            }
        }
        let kind = self.kind();
        // photos/GIFs: single click toggles the bottom bar cleanly
        if matches!(kind, Some(Kind::Image | Kind::Animated)) && resp.clicked() {
            if self.controls_hidden {
                self.show_controls_now(now);
            } else {
                self.hide_controls_now(now);
            }
        }
        // video: single click = play/pause, double click = fullscreen, wheel = volume
        if kind == Some(Kind::Video) && matches!(self.view, View::Media { .. }) {
            let (down, focused) = ctx.input(|i| (i.pointer.primary_down(), i.focused));
            match self.clicks.feed(now, down, hover, focused) {
                Some(Click::Single) => self.toggle_play(now),
                Some(Click::Double) => self.toggle_fullscreen(ctx),
                None => {}
            }
            if down || resp.clicked() {
                ctx.request_repaint_after(Duration::from_millis(550));
            }
            let wheel = wheel_y(ctx);
            if hover && wheel != 0.0 {
                self.set_volume(self.prefs.volume + if wheel > 0.0 { 5 } else { -5 });
            }
            resp.context_menu(|ui| {
                self.tracks_menu(ui);
                ui.separator();
                self.format_menu(ui);
            });
        }
    }

    pub(super) fn draw_photo(
        &mut self,
        ui: &mut Ui,
        resp: &egui::Response,
        area: Rect,
        tex: egui::TextureId,
        size: [usize; 2],
    ) {
        let rotated = self.rotation % 180 == 90;
        let (iw, ih) = if rotated {
            (size[1] as f32, size[0] as f32)
        } else {
            (size[0] as f32, size[1] as f32)
        };
        let base = match self.fit {
            Fit::Window => (area.width() / iw).min(area.height() / ih),
            Fit::Width => area.width() / iw,
            Fit::Actual => 1.0 / ui.ctx().pixels_per_point(),
        };
        let scale = base * self.zoom;
        let shown = vec2(iw, ih) * scale;
        // wheel: zoom (long photos scroll; Ctrl+wheel always zooms); drag pans
        let (wheel, ctrl) = (wheel_y(ui.ctx()), ui.ctx().input(|i| i.modifiers.ctrl));
        if resp.hovered() && wheel != 0.0 {
            if self.fit == Fit::Width && !ctrl && shown.y > area.height() {
                self.pan.y += wheel;
            } else {
                self.zoom_step(if wheel > 0.0 { 1.25 } else { 1.0 / 1.25 });
            }
        }
        if resp.dragged() {
            self.pan += resp.drag_delta();
        }
        // keep the picture covering the view where it can, centred where it can't
        let limit = ((shown - area.size()) / 2.0).max(Vec2::ZERO);
        let top_align = if self.fit == Fit::Width && shown.y > area.height() {
            limit.y
        } else {
            0.0
        };
        self.pan = self.pan.clamp(-limit, limit);
        if self.fit == Fit::Width && self.zoom == 1.0 && self.pan == Vec2::ZERO && top_align > 0.0 {
            self.pan.y = top_align; // long photos open at the top
        }
        let center = area.center() + self.pan;
        let draw_size = if rotated {
            vec2(shown.y, shown.x)
        } else {
            shown
        };
        let rect = Rect::from_center_size(center, draw_size);
        // the frost follows the picture's rectangle (unrotated: close enough for a blur)
        self.backdrop.picture = Some(rect);
        let img = egui::Image::from_texture((tex, draw_size))
            .rotate((self.rotation as f32).to_radians(), Vec2::splat(0.5));
        let mut clipped = ui.new_child(egui::UiBuilder::new().max_rect(area));
        clipped.set_clip_rect(area);
        img.paint_at(&clipped, rect);
    }

    pub(super) fn zoom_step(&mut self, factor: f32) {
        if matches!(self.view, View::Image { .. } | View::Anim { .. }) {
            let z = (self.zoom * factor).clamp(0.25, 8.0);
            self.pan *= z / self.zoom; // keep the point at the centre in view
            self.zoom = z;
        }
    }

    pub(super) fn set_fit(&mut self, fit: Fit) {
        self.fit = fit;
        self.zoom = 1.0;
        self.pan = Vec2::ZERO;
    }

    pub(super) fn format_menu(&mut self, ui: &mut Ui) {
        let auto = !self.prefs.aspect.active();
        if ui
            .radio(auto, self.text(self.t("ratioAuto"), 14.0, Color32::WHITE))
            .clicked()
        {
            self.prefs.aspect = Aspect::default();
            ui.close();
        }
        for (mode, key) in [
            ("stretch", "ratioStretch"),
            ("crop", "ratioCrop"),
            ("canvas", "ratioCanvas"),
        ] {
            ui.menu_button(self.text(self.t(key), 14.0, Color32::WHITE), |ui| {
                for group in aspect::PRESET_GROUPS {
                    for (label, w, h) in *group {
                        let on = self.prefs.aspect == Aspect::new(mode, *w, *h);
                        if ui.radio(on, *label).clicked() {
                            self.prefs.aspect = Aspect::new(mode, *w, *h);
                            ui.close();
                        }
                    }
                    ui.separator();
                }
                if ui
                    .button(self.text(self.t("ratioCustom"), 14.0, Color32::WHITE))
                    .clicked()
                {
                    self.custom_mode = Some(mode);
                    self.custom_text = self.prefs.custom_ratio.clone();
                    ui.close();
                }
            });
        }
        ui.separator();
        let label = self.text(self.t("ratioRemember"), 14.0, Color32::WHITE);
        ui.checkbox(&mut self.prefs.aspect_remember, label);
        let fill = if self.prefs.video_fill {
            "fitMode"
        } else {
            "fillMode"
        };
        if ui
            .button(self.text(self.t(fill), 14.0, Color32::WHITE))
            .clicked()
        {
            self.prefs.video_fill = !self.prefs.video_fill;
            ui.close();
        }
    }

    pub(super) fn custom_ratio_dialog(&mut self, ctx: &egui::Context) {
        let Some(mode) = self.custom_mode else { return };
        let mut open = true;
        let mut apply = None;
        egui::Window::new(self.text(self.t("ratioDlgTitle"), 15.0, Color32::WHITE))
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .open(&mut open)
            .show(ctx, |ui| {
                ui.label(self.text(self.t("ratioDlgHint"), 13.0, Color32::from_gray(200)));
                let r = ui.text_edit_singleline(&mut self.custom_text);
                r.request_focus();
                let parsed = aspect::parse_ratio(&self.custom_text);
                if parsed.is_none() && !self.custom_text.trim().is_empty() {
                    ui.label(self.text(
                        self.t("ratioDlgInvalid"),
                        13.0,
                        Color32::from_rgb(250, 120, 120),
                    ));
                }
                ui.horizontal(|ui| {
                    let ok = ui.add_enabled(
                        parsed.is_some(),
                        egui::Button::new(self.text(self.t("ratioApply"), 14.0, Color32::WHITE)),
                    );
                    if ok.clicked() || (parsed.is_some() && ui.input(|i| i.key_pressed(Key::Enter)))
                    {
                        apply = parsed;
                    }
                    if ui
                        .button(self.text(self.t("ratioCancel"), 14.0, Color32::WHITE))
                        .clicked()
                        || ui.input(|i| i.key_pressed(Key::Escape))
                    {
                        self.custom_mode = None;
                    }
                });
            });
        if let Some((w, h)) = apply {
            self.prefs.aspect = Aspect::new(mode, w, h);
            self.prefs.custom_ratio = self.custom_text.clone();
            self.custom_mode = None;
        }
        if !open {
            self.custom_mode = None;
        }
    }
}

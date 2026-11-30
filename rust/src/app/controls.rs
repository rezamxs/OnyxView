//! The floating control bar and the keyboard shortcuts.

use super::*;

impl OnyxApp {
    pub(super) fn control_bar(&mut self, ui: &mut Ui, ctx: &egui::Context, now: f64) -> Rect {
        let c = logic::controls_for_kind(self.kind().map_or("video", Kind::as_str));
        let lang = self.prefs.lang;
        let area = ui.max_rect();
        let width = (area.width() - 32.0).clamp(200.0, 900.0);
        let r = egui::Area::new(egui::Id::unique("controls"))
            .fixed_pos(pos2(
                area.center().x - width / 2.0,
                area.max.y - if c.seek { 96.0 } else { 64.0 },
            ))
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(Color32::from_rgba_unmultiplied(24, 24, 30, 225))
                    .corner_radius(14.0)
                    .inner_margin(8.0)
                    .show(ui, |ui| {
                        ui.set_width(width - 16.0);
                        if c.seek {
                            ui.horizontal(|ui| {
                                let (pos, len) = match &self.engine {
                                    Some(Ok(e)) if self.media_active => (e.time(), e.length()),
                                    _ => (0, 0),
                                };
                                let hours = len >= 3_600_000;
                                let shown = self.seek_drag.unwrap_or(pos as f32);
                                let time = format!(
                                    "{} / {}",
                                    fmt_time(shown as i64, hours, lang),
                                    if len > 0 {
                                        fmt_time(len, hours, lang)
                                    } else {
                                        tr(lang, "unknownTime").into()
                                    }
                                );
                                let slider_w = (ui.available_width() - 120.0).max(80.0);
                                let mut v = shown;
                                ui.spacing_mut().slider_width = slider_w;
                                let s = ui.add(
                                    egui::Slider::new(&mut v, 0.0..=(len.max(1) as f32))
                                        .show_value(false),
                                );
                                s.widget_info(|| egui::WidgetInfo::slider(true, v as f64, "Seek"));
                                if s.dragged() || s.changed() {
                                    self.seek_drag = Some(v);
                                }
                                if s.drag_stopped() || (s.changed() && !s.dragged()) {
                                    if let Some(Ok(e)) = &self.engine {
                                        e.set_time(v as i64);
                                    }
                                    self.seek_drag = None;
                                }
                                ui.label(bidi::job(
                                    &time,
                                    FontId::monospace(13.0),
                                    Color32::from_gray(220),
                                ));
                            });
                        }
                        ui.horizontal(|ui| {
                            // the pill stays left-to-right in both languages (as in Python)
                            let icon_btn =
                                |ui: &mut Ui, app: &Self, icon: &str, tip: &'static str| {
                                    let b = app
                                        .icons
                                        .image(icon, 20.0)
                                        .map(egui::Button::image)
                                        .unwrap_or_else(|| egui::Button::new(icon.to_string()));
                                    let r = ui.add(b);
                                    let tip_text = tr(lang, tip);
                                    r.widget_info(|| {
                                        egui::WidgetInfo::labeled(
                                            egui::Role::Button,
                                            true,
                                            tip_text,
                                        )
                                    });
                                    r.on_hover_text(app.text(tip_text, 13.0, Color32::WHITE))
                                };
                            if icon_btn(ui, self, "skip-back", "prev").clicked() {
                                self.prev_file();
                            }
                            if c.play {
                                let playing = self.is_playing();
                                if icon_btn(
                                    ui,
                                    self,
                                    if playing { "pause" } else { "play" },
                                    if playing { "pause" } else { "play" },
                                )
                                .clicked()
                                {
                                    self.toggle_play(now);
                                }
                            }
                            if icon_btn(ui, self, "skip-forward", "next").clicked() {
                                self.next_file();
                            }
                            if c.volume {
                                let muted = self.prefs.muted || self.prefs.volume == 0;
                                if icon_btn(
                                    ui,
                                    self,
                                    if muted { "volume-x" } else { "volume-2" },
                                    if self.prefs.muted { "unmute" } else { "mute" },
                                )
                                .clicked()
                                {
                                    self.toggle_mute();
                                }
                                let mut vol = self.prefs.volume;
                                if ui
                                    .scope(|ui| {
                                        ui.spacing_mut().slider_width = 80.0;
                                        ui.add(
                                            egui::Slider::new(&mut vol, 0..=100).show_value(false),
                                        )
                                    })
                                    .inner
                                    .changed()
                                {
                                    self.set_volume(vol);
                                }
                            }
                            if c.speed {
                                let mut idx = self.speed_idx;
                                egui::ComboBox::from_id_salt("speed")
                                    .width(56.0)
                                    .selected_text(self.text(
                                        &digits(lang, &format!("{}×", SPEED_STEPS[idx])),
                                        13.0,
                                        Color32::WHITE,
                                    ))
                                    .show_ui(ui, |ui| {
                                        for (i, s) in SPEED_STEPS.iter().enumerate() {
                                            ui.selectable_value(
                                                &mut idx,
                                                i,
                                                self.text(
                                                    &digits(lang, &format!("{s}×")),
                                                    13.0,
                                                    Color32::WHITE,
                                                ),
                                            );
                                        }
                                    });
                                if idx != self.speed_idx {
                                    self.set_speed(idx);
                                }
                            }
                            if c.looping {
                                let r = icon_btn(ui, self, "repeat", "loop");
                                if self.prefs.looping {
                                    ui.painter().rect_stroke(
                                        r.rect,
                                        4.0,
                                        egui::Stroke::new(1.5, ACCENT),
                                        egui::StrokeKind::Inside,
                                    );
                                }
                                if r.clicked() {
                                    self.prefs.looping = !self.prefs.looping;
                                }
                            }
                            if c.fill == Some(true) {
                                let r = icon_btn(
                                    ui,
                                    self,
                                    "crop",
                                    if self.prefs.video_fill {
                                        "fitMode"
                                    } else {
                                        "fillMode"
                                    },
                                );
                                if self.prefs.video_fill {
                                    ui.painter().rect_stroke(
                                        r.rect,
                                        4.0,
                                        egui::Stroke::new(1.5, ACCENT),
                                        egui::StrokeKind::Inside,
                                    );
                                }
                                if r.clicked() {
                                    self.prefs.video_fill = !self.prefs.video_fill;
                                }
                            }
                            let fs = if self.fullscreen {
                                ("minimize", "exitFullscreen")
                            } else {
                                ("maximize", "fullscreen")
                            };
                            if icon_btn(ui, self, fs.0, fs.1).clicked() {
                                self.toggle_fullscreen(ctx);
                            }
                        });
                    });
            });
        r.response.rect
    }

    pub(super) fn shortcuts(&mut self, ctx: &egui::Context, now: f64) {
        if ctx.egui_wants_keyboard_input() {
            return; // typing in the custom-ratio field
        }
        let pressed = |m: Modifiers, k: Key| ctx.input_mut(|i| i.consume_key(m, k));
        let none = Modifiers::NONE;
        let kind = self.kind();
        let photo = matches!(kind, Some(Kind::Image | Kind::Animated));
        if pressed(none, Key::Space) {
            self.toggle_play(now);
        }
        if pressed(none, Key::ArrowLeft) {
            if self.sidebar_focus {
                self.sidebar_sel = self.sidebar_sel.saturating_sub(1);
                self.scroll_to_current = true;
            } else if photo {
                self.prev_file();
            } else {
                self.seek_by(-5000);
            }
        }
        if pressed(none, Key::ArrowRight) {
            if self.sidebar_focus {
                self.sidebar_sel =
                    (self.sidebar_sel + 1).min(self.playlist.len().saturating_sub(1));
                self.scroll_to_current = true;
            } else if photo {
                self.next_file();
            } else {
                self.seek_by(5000);
            }
        }
        if pressed(none, Key::ArrowUp) {
            if self.sidebar_focus {
                self.sidebar_sel = self.sidebar_sel.saturating_sub(1);
                self.scroll_to_current = true;
            } else {
                self.set_volume(self.prefs.volume + 5);
            }
        }
        if pressed(none, Key::ArrowDown) {
            if self.sidebar_focus {
                self.sidebar_sel =
                    (self.sidebar_sel + 1).min(self.playlist.len().saturating_sub(1));
                self.scroll_to_current = true;
            } else {
                self.set_volume(self.prefs.volume - 5);
            }
        }
        if self.sidebar_focus && pressed(none, Key::Enter) {
            self.play_index(self.sidebar_sel);
        }
        if pressed(none, Key::P) {
            self.prev_file();
        }
        if pressed(none, Key::N) {
            self.next_file();
        }
        if pressed(none, Key::M) {
            self.toggle_mute();
        }
        if pressed(none, Key::L) {
            self.prefs.looping = !self.prefs.looping;
        }
        if pressed(none, Key::F) || pressed(none, Key::F11) {
            self.toggle_fullscreen(ctx);
        }
        if self.fullscreen && pressed(none, Key::Escape) {
            self.exit_fullscreen();
        }
        if pressed(Modifiers::COMMAND, Key::O) {
            self.open_files_dialog();
        }
        if pressed(Modifiers::COMMAND, Key::B) {
            self.prefs.show_sidebar = !self.prefs.show_sidebar;
        }
        if pressed(none, Key::Plus)
            || pressed(Modifiers::SHIFT, Key::Equals)
            || pressed(none, Key::Equals)
            || pressed(Modifiers::SHIFT, Key::Plus)
        {
            self.zoom_step(1.25);
        }
        if pressed(none, Key::Minus) {
            self.zoom_step(1.0 / 1.25);
        }
        if pressed(none, Key::Num0) {
            self.set_fit(Fit::Window);
        }
        if pressed(none, Key::I) {
            self.info_chip = !self.info_chip;
        }
        if pressed(none, Key::A) && kind == Some(Kind::Video) {
            self.format_window = !self.format_window;
        }
        let dropped: Vec<PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_path_buf())
                .collect()
        });
        if !dropped.is_empty() {
            self.append_paths(dropped);
        }
    }
}

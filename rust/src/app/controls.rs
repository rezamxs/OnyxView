//! The one glass bar at the bottom (file actions, playback, view controls,
//! a ⋯ menu for whatever does not fit), the open dialogs and the keyboard
//! shortcuts.

use super::*;

/// Icon button side, icon size and the gap between items, in points.
const BTN: f32 = 32.0;
const ICON: f32 = 18.0;
const GAP: f32 = 6.0;
const VOLUME_W: f32 = 84.0;
const SPEED_W: f32 = 58.0;
const ZOOM_PCT_W: f32 = 46.0;

/// One control of the bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Item {
    Open,
    Folder,
    Files,
    Prev,
    Play,
    Next,
    Mute,
    Volume,
    Speed,
    Subs,
    Loop,
    Fill,
    ZoomOut,
    ZoomPct,
    ZoomIn,
    FitWindow,
    FitWidth,
    Actual,
    Rotate,
    Fullscreen,
}

/// A place in the row: an item, the gap between file actions and
/// playback, or the ⋯ menu.
#[derive(Clone, Copy)]
enum Slot {
    It(Item),
    Gap,
    More,
}

/// Where an item sits: file actions lead (left in English, right in
/// Persian), playback follows them, view controls trail.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Side {
    Lead,
    Middle,
    Trail,
}

impl Item {
    /// (width in points, rank: a lower rank stays in the bar longer, side)
    fn spec(self) -> (f32, u8, Side) {
        use Item::*;
        use Side::*;
        match self {
            Play => (BTN, 0, Middle),
            Fullscreen => (BTN, 1, Trail),
            Prev => (BTN, 2, Middle),
            Next => (BTN, 3, Middle),
            Mute => (BTN, 4, Middle),
            ZoomIn => (BTN, 4, Trail),
            Open => (BTN, 5, Lead),
            ZoomOut => (BTN, 5, Trail),
            Files => (BTN, 6, Lead),
            FitWindow => (BTN, 6, Trail),
            Subs => (BTN, 7, Trail),
            Rotate => (BTN, 7, Trail),
            Speed => (SPEED_W, 8, Trail),
            ZoomPct => (ZOOM_PCT_W, 8, Trail),
            Fill => (BTN, 9, Trail),
            FitWidth => (BTN, 9, Trail),
            Loop => (BTN, 10, Trail),
            Actual => (BTN, 10, Trail),
            Volume => (VOLUME_W, 11, Middle),
            Folder => (BTN, 12, Lead),
        }
    }
}

/// The items that fit in `avail` points (each takes its width + GAP), the
/// most important first; the rest go to the ⋯ menu. Both keep bar order.
pub(super) fn fit_items(items: &[Item], avail: f32) -> (Vec<Item>, Vec<Item>) {
    let mut ranked: Vec<usize> = (0..items.len()).collect();
    ranked.sort_by_key(|&i| items[i].spec().1);
    let (mut used, mut keep) = (0.0, vec![false; items.len()]);
    for i in ranked {
        let w = items[i].spec().0 + GAP;
        if used + w <= avail {
            used += w;
            keep[i] = true;
        }
    }
    let (shown, more) = items.iter().zip(keep).partition::<Vec<_>, _>(|(_, k)| *k);
    (
        shown.into_iter().map(|(i, _)| *i).collect(),
        more.into_iter().map(|(i, _)| *i).collect(),
    )
}

impl OnyxApp {
    /// The bar's items for what is open, in bar order.
    fn bar_items(&self) -> Vec<Item> {
        use Item::*;
        let mut items = vec![Open, Folder, Files];
        if self.index.is_none() {
            return items; // welcome: only the ways in
        }
        let c = logic::controls_for_kind(self.kind().map_or("video", Kind::as_str));
        items.push(Prev);
        if c.play {
            items.push(Play);
        }
        items.push(Next);
        if c.volume {
            items.extend([Mute, Volume]);
        }
        if c.speed {
            items.push(Speed);
        }
        if c.volume && self.media_active {
            items.push(Subs);
        }
        if c.zoom {
            items.extend([ZoomOut, ZoomPct, ZoomIn, FitWindow, FitWidth, Actual]);
        }
        if c.rotate {
            items.push(Rotate);
        }
        if c.looping {
            items.push(Loop);
        }
        if c.fill == Some(true) {
            items.push(Fill);
        }
        items.push(Fullscreen);
        items
    }

    /// The one floating glass bar at the bottom of the picture: a seek row
    /// for video/audio, then one row of icon buttons. Nothing ever scrolls:
    /// what does not fit goes into the ⋯ menu, least important first.
    /// Persian mirrors the row (file actions on the right); the playback
    /// buttons and the seek bar stay left to right, as in media players.
    pub(super) fn control_bar(&mut self, ui: &mut Ui, ctx: &egui::Context, now: f64) -> Rect {
        let c = logic::controls_for_kind(self.kind().map_or("video", Kind::as_str));
        let seek = c.seek && self.index.is_some();
        let area = ui.max_rect();
        let items = self.bar_items();
        // the room for items: the bar minus its margins, the ⋯ button and
        // the gap between file actions and playback
        let max_w = (area.width() - 24.0).clamp(120.0, 920.0);
        let extras = BTN + GAP + 14.0;
        let (shown, more) = fit_items(&items, max_w - 2.0 * 10.0 - extras);
        let natural: f32 = shown.iter().map(|i| i.spec().0 + GAP).sum::<f32>() + extras;
        // a film gets the wide bar (room for the seek bar); photos and the
        // welcome page a pill just wide enough for their buttons
        let inner_w = if seek { max_w - 20.0 } else { natural };
        let bd = std::mem::take(&mut self.backdrop);
        let fa = self.prefs.lang == Lang::Fa;
        let native = self.native_video();
        // no fade-in over a native picture: its hole would show black first
        let fade = !native;
        let r = egui::Area::new(egui::Id::unique("bar"))
            .order(egui::Order::Foreground)
            .fade_in(fade)
            .fixed_pos(pos2(area.center().x, area.max.y - 14.0))
            .pivot(Align2::CENTER_BOTTOM)
            .show(ctx, |ui| {
                bd.glass_panel_over(ui, 20, 12, native, |ui| {
                    ui.set_width(inner_w);
                    ui.spacing_mut().item_spacing = vec2(GAP, 6.0);
                    ui.spacing_mut().button_padding = vec2((BTN - ICON) / 2.0, (BTN - ICON) / 2.0);
                    theme::quiet_buttons(ui);
                    if seek {
                        self.seek_row(ui);
                    }
                    let side = |s: Side| shown.iter().filter(move |i| i.spec().2 == s).copied();
                    let (lead, middle, trail): (Vec<_>, Vec<_>, Vec<_>) = (
                        side(Side::Lead).map(Slot::It).collect(),
                        side(Side::Middle).map(Slot::It).collect(),
                        side(Side::Trail).map(Slot::It).collect(),
                    );
                    let gap = if lead.is_empty() || middle.is_empty() {
                        vec![]
                    } else {
                        vec![Slot::Gap]
                    };
                    // visual order, left to right, of the two ends of the row
                    let (left, right) = if fa {
                        let rev = |v: Vec<Slot>| v.into_iter().rev().collect::<Vec<_>>();
                        (
                            [vec![Slot::More], rev(trail)].concat(),
                            [middle, gap, rev(lead)].concat(),
                        )
                    } else {
                        (
                            [lead, gap, middle].concat(),
                            [trail, vec![Slot::More]].concat(),
                        )
                    };
                    ui.horizontal(|ui| {
                        ui.set_min_height(BTN);
                        for slot in left {
                            self.bar_slot(ui, ctx, slot, &more, now);
                        }
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            for slot in right.into_iter().rev() {
                                self.bar_slot(ui, ctx, slot, &more, now);
                            }
                        });
                    });
                });
            });
        self.backdrop = bd;
        r.response.rect
    }

    fn bar_slot(&mut self, ui: &mut Ui, ctx: &egui::Context, slot: Slot, more: &[Item], now: f64) {
        match slot {
            Slot::It(item) => self.bar_item(ui, ctx, item, now),
            Slot::Gap => ui.add_space(8.0),
            Slot::More => self.bar_more(ui, ctx, more, now),
        }
    }

    /// Seek slider and the time.
    fn seek_row(&mut self, ui: &mut Ui) {
        let lang = self.prefs.lang;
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
            // the time at the right edge, the seek bar takes the rest
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                theme::timecode(ui, &time, 13.5);
                ui.add_space(4.0);
                let mut v = shown;
                let w = ui.available_width().max(60.0);
                let s = theme::slider(ui, &mut v, len.max(1) as f32, w, "Seek");
                if len > 0
                    && (s.hovered() || s.dragged())
                    && let Some(pos_px) = ui.ctx().pointer_hover_pos()
                {
                    let frac = ((pos_px.x - s.rect.left()) / s.rect.width()).clamp(0.0, 1.0);
                    let preview = fmt_time((frac * len as f32) as i64, hours, lang);
                    let tip_x = pos_px.x.clamp(s.rect.left() + 24.0, s.rect.right() - 24.0);
                    egui::Area::new(egui::Id::unique("seek_preview"))
                        .order(egui::Order::Tooltip)
                        .interactable(false)
                        .fixed_pos(pos2(tip_x, s.rect.top() - 8.0))
                        .pivot(Align2::CENTER_BOTTOM)
                        .show(ui.ctx(), |ui| {
                            egui::Frame::new()
                                .fill(Color32::from_rgba_unmultiplied(18, 20, 28, 240))
                                .stroke(theme::rim())
                                .corner_radius(8)
                                .inner_margin(egui::Margin::symmetric(8, 4))
                                .show(ui, |ui| {
                                    ui.label(
                                        egui::RichText::new(preview)
                                            .size(12.5)
                                            .color(Color32::WHITE),
                                    );
                                });
                        });
                }
                if s.dragged() || s.changed() {
                    self.seek_drag = Some(v);
                }
                if s.drag_stopped() || (s.changed() && !s.dragged()) {
                    if let Some(Ok(e)) = &self.engine {
                        e.set_time(v as i64);
                    }
                    self.seek_drag = None;
                }
            });
        });
    }

    /// (icon, tooltip / menu text key, toggled) of an icon item.
    fn item_look(&self, item: Item) -> (&'static str, &'static str, Option<bool>) {
        use Item::*;
        let playing = self.is_playing();
        let muted = self.prefs.muted || self.prefs.volume == 0;
        match item {
            Open => ("folder-open", "openFile", None),
            Folder => ("folder", "openFolder", None),
            Files => ("list", "playlist", Some(self.prefs.show_sidebar)),
            Prev => ("skip-back", "prev", None),
            Play if playing => ("pause", "pause", None),
            Play => ("play", "play", None),
            Next => ("skip-forward", "next", None),
            Mute => (
                if muted { "volume-x" } else { "volume-2" },
                if self.prefs.muted { "unmute" } else { "mute" },
                None,
            ),
            Subs => ("captions", "subtitles", None),
            Loop => ("repeat", "loop", Some(self.prefs.looping)),
            Fill if self.prefs.video_fill => ("crop", "fitMode", Some(true)),
            Fill => ("crop", "fillMode", Some(false)),
            ZoomOut => ("zoom-out", "zoomOut", None),
            ZoomIn => ("zoom-in", "zoomIn", None),
            FitWindow => ("fit", "zoomFit", Some(self.fit == Fit::Window)),
            FitWidth => ("move-horizontal", "fitWidth", Some(self.fit == Fit::Width)),
            Actual => ("scan", "fit100", Some(self.fit == Fit::Actual)),
            Rotate => ("rotate-ccw", "rotate", None),
            Fullscreen if self.fullscreen => ("minimize", "exitFullscreen", None),
            Fullscreen => ("maximize", "fullscreen", None),
            Volume | Speed | ZoomPct => ("", "", None),
        }
    }

    /// A square icon button with its tooltip and accessible name.
    fn icon_button(
        &self,
        ui: &mut Ui,
        icon: &str,
        tip: &'static str,
        on: Option<bool>,
    ) -> egui::Response {
        let on_tint = if on == Some(true) {
            theme::ACCENT_TEXT
        } else {
            Color32::WHITE
        };
        let b = match self.icons.image(icon, ICON) {
            Some(img) => egui::Button::image(img.tint(on_tint)),
            None => egui::Button::new(icon.to_string()),
        };
        let r = ui.add(b.min_size(vec2(BTN, BTN)).selected(on.unwrap_or(false)));
        let name = tr(self.prefs.lang, tip);
        r.widget_info(|| match on {
            Some(on) => egui::WidgetInfo::selected(egui::Role::Button, true, on, name),
            None => egui::WidgetInfo::labeled(egui::Role::Button, true, name),
        });
        r.on_hover_text(self.text(name, 13.0, Color32::WHITE))
    }

    fn bar_item(&mut self, ui: &mut Ui, ctx: &egui::Context, item: Item, now: f64) {
        let lang = self.prefs.lang;
        match item {
            Item::Volume => {
                let mut vol = self.prefs.volume as f32;
                if theme::slider(ui, &mut vol, 100.0, VOLUME_W, tr(lang, "volume")).changed() {
                    self.set_volume(vol.round() as i32);
                }
            }
            Item::Speed => {
                let mut idx = self.speed_idx;
                egui::ComboBox::from_id_salt("speed")
                    .width(SPEED_W - 8.0)
                    .selected_text(self.text(
                        &digits(lang, &format!("{}×", SPEED_STEPS[idx])),
                        13.0,
                        Color32::WHITE,
                    ))
                    .show_ui(ui, |ui| self.speed_list(ui, &mut idx));
                if idx != self.speed_idx {
                    self.set_speed(idx);
                }
            }
            Item::ZoomPct => {
                let pct = digits(lang, &format!("{}%", (self.zoom * 100.0).round() as i32));
                ui.add_sized(
                    vec2(ZOOM_PCT_W, BTN),
                    egui::Label::new(self.text(&pct, 13.0, Color32::from_gray(210))),
                );
            }
            Item::Subs => {
                let (icon, tip, on) = self.item_look(item);
                let r = self.icon_button(ui, icon, tip, on);
                egui::Popup::menu(&r).show(|ui| self.tracks_menu(ui));
            }
            Item::Play => {
                let (icon, tip, on) = self.item_look(item);
                let clicked = ui
                    .scope(|ui| {
                        let w = &mut ui.visuals_mut().widgets;
                        w.inactive.weak_bg_fill = ACCENT.gamma_multiply(0.24);
                        w.inactive.bg_stroke = egui::Stroke::new(1.0, ACCENT.gamma_multiply(0.55));
                        w.hovered.weak_bg_fill = ACCENT.gamma_multiply(0.38);
                        w.hovered.bg_stroke = egui::Stroke::new(1.0, ACCENT.gamma_multiply(0.8));
                        w.active.weak_bg_fill = ACCENT.gamma_multiply(0.5);
                        self.icon_button(ui, icon, tip, on).clicked()
                    })
                    .inner;
                if clicked {
                    self.do_item(ctx, item, now);
                }
            }
            _ => {
                let (icon, tip, on) = self.item_look(item);
                if self.icon_button(ui, icon, tip, on).clicked() {
                    self.do_item(ctx, item, now);
                }
            }
        }
    }

    fn speed_list(&self, ui: &mut Ui, idx: &mut usize) {
        for (i, s) in SPEED_STEPS.iter().enumerate() {
            let label = self.text(
                &digits(self.prefs.lang, &format!("{s}×")),
                13.0,
                Color32::WHITE,
            );
            ui.selectable_value(idx, i, label);
        }
    }

    /// What clicking an icon item does (bar button or ⋯ menu entry).
    fn do_item(&mut self, ctx: &egui::Context, item: Item, now: f64) {
        use Item::*;
        match item {
            Open => self.open_files_dialog(),
            Folder => self.open_folder_dialog(),
            Files => self.prefs.show_sidebar = !self.prefs.show_sidebar,
            Prev => self.prev_file(),
            Play => self.toggle_play(now),
            Next => self.next_file(),
            Mute => self.toggle_mute(),
            Loop => self.prefs.looping = !self.prefs.looping,
            Fill => self.prefs.video_fill = !self.prefs.video_fill,
            ZoomOut => self.zoom_step(1.0 / 1.25),
            ZoomIn => self.zoom_step(1.25),
            FitWindow => self.set_fit(Fit::Window),
            FitWidth => self.set_fit(Fit::Width),
            Actual => self.set_fit(Fit::Actual),
            Rotate => {
                self.rotation = (self.rotation + 90) % 360;
                self.pan = Vec2::ZERO;
            }
            Fullscreen => self.toggle_fullscreen(ctx),
            Volume | Speed | ZoomPct | Subs => {}
        }
    }

    /// The ⋯ button: what did not fit, then auto-hide, settings, language.
    fn bar_more(&mut self, ui: &mut Ui, ctx: &egui::Context, more: &[Item], now: f64) {
        let r = self.icon_button(ui, "ellipsis", "more", None);
        egui::Popup::menu(&r).show(|ui| {
            ui.set_min_width(180.0);
            let lang = self.prefs.lang;
            for &item in more {
                match item {
                    Item::Volume => {
                        let mut vol = self.prefs.volume as f32;
                        if theme::slider(ui, &mut vol, 100.0, 140.0, tr(lang, "volume")).changed() {
                            self.set_volume(vol.round() as i32);
                        }
                    }
                    Item::Speed => {
                        let mut idx = self.speed_idx;
                        ui.menu_button(self.text(tr(lang, "speed"), 14.0, Color32::WHITE), |ui| {
                            self.speed_list(ui, &mut idx)
                        });
                        if idx != self.speed_idx {
                            self.set_speed(idx);
                        }
                    }
                    Item::ZoomPct => {}
                    Item::Subs => self.tracks_menu(ui),
                    _ => {
                        let (icon, tip, on) = self.item_look(item);
                        let text = self.text(tr(lang, tip), 14.0, Color32::WHITE);
                        let b = match self.icons.image(icon, 16.0) {
                            Some(img) => egui::Button::image_and_text(img, text),
                            None => egui::Button::new(text),
                        };
                        if ui.add(b.selected(on.unwrap_or(false))).clicked() {
                            self.do_item(ctx, item, now);
                            ui.close();
                        }
                    }
                }
            }
            if !more.is_empty() {
                ui.separator();
            }
            let label = self.text(tr(lang, "autoHide"), 14.0, Color32::WHITE);
            ui.checkbox(&mut self.prefs.auto_hide, label);
            if ui
                .button(self.text(tr(lang, "settings"), 14.0, Color32::WHITE))
                .clicked()
            {
                self.settings_open = true;
                ui.close();
            }
            if ui
                .button(self.text(tr(lang, "language"), 14.0, Color32::WHITE))
                .clicked()
            {
                self.prefs.lang = if lang == Lang::Fa { Lang::En } else { Lang::Fa };
                self.update_title(ctx);
                ui.close();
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
        if pressed(none, Key::Escape) {
            if self.fullscreen {
                self.exit_fullscreen();
            } else if self.custom_mode.is_some() {
                self.custom_mode = None;
            } else if self.format_window {
                self.format_window = false;
            } else if self.settings_open {
                self.settings_open = false;
            } else if !self.controls_hidden && self.index.is_some() {
                self.hide_controls_now(now);
            }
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
        if kind == Some(Kind::Video) {
            if pressed(none, Key::B) {
                self.cycle_audio();
            }
            if pressed(none, Key::V) {
                self.cycle_subs();
            }
            if pressed(none, Key::G) {
                self.sub_delay_by(-100);
            }
            if pressed(none, Key::H) {
                self.sub_delay_by(100);
            }
        } else if kind == Some(Kind::Audio) && pressed(none, Key::B) {
            self.cycle_audio();
        }
        // keyboard media keys (while the window has focus; no system media controls)
        if pressed(none, Key::MediaPlayPause) {
            self.toggle_play(now);
        }
        if pressed(none, Key::MediaStop)
            && let Some(Ok(e)) = &self.engine
            && self.media_active
        {
            e.set_pause(true);
            e.set_time(0);
        }
        if pressed(none, Key::MediaTrackNext) {
            self.next_file();
        }
        if pressed(none, Key::MediaTrackPrevious) {
            self.prev_file();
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

    /// Audio and subtitle tracks (control bar menu and right-click menu).
    pub(super) fn tracks_menu(&mut self, ui: &mut Ui) {
        let Some(Ok(e)) = &self.engine else { return };
        if !self.media_active {
            return;
        }
        let (audio, cur_a) = (e.audio_tracks(), e.audio_track());
        let video = self.kind() == Some(Kind::Video);
        let (subs, cur_s) = if video {
            (e.sub_tracks(), e.sub_track())
        } else {
            (Vec::new(), -1)
        };
        let (mut pick_a, mut pick_s, mut load) = (None, None, false);
        ui.set_min_width(180.0); // one width for the menu and its submenus
        ui.menu_button(
            self.text(self.t("audioTrack"), 14.0, Color32::WHITE),
            |ui| {
                for t in audio.iter().filter(|t| t.id >= 0) {
                    if ui
                        .radio(t.id == cur_a, self.text(&t.name, 14.0, Color32::WHITE))
                        .clicked()
                    {
                        pick_a = Some(t.id);
                        ui.close();
                    }
                }
            },
        );
        if video {
            ui.menu_button(self.text(self.t("subtitles"), 14.0, Color32::WHITE), |ui| {
                for t in &subs {
                    let name = if t.id < 0 { self.t("subOff") } else { &t.name };
                    if ui
                        .radio(t.id == cur_s, self.text(name, 14.0, Color32::WHITE))
                        .clicked()
                    {
                        pick_s = Some(t.id);
                        ui.close();
                    }
                }
                ui.separator();
                if ui
                    .button(self.text(self.t("subLoad"), 14.0, Color32::WHITE))
                    .clicked()
                {
                    load = true;
                    ui.close();
                }
            });
        }
        if let Some(Ok(e)) = &self.engine {
            if let Some(id) = pick_a {
                e.set_audio_track(id);
            }
            if let Some(id) = pick_s {
                e.set_sub_track(id);
            }
        }
        if load {
            self.load_subtitle_dialog();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Item::*;

    const VIDEO: [Item; 13] = [
        Open, Folder, Files, Prev, Play, Next, Mute, Volume, Speed, Subs, Loop, Fill, Fullscreen,
    ];

    fn width(items: &[Item]) -> f32 {
        items.iter().map(|i| i.spec().0 + GAP).sum()
    }

    #[test]
    fn everything_fits_a_1366_px_window() {
        // 1366 px screen, sidebar open: the bar is ~900 px wide
        let (shown, more) = fit_items(&VIDEO, 900.0 - 20.0 - BTN - GAP - 14.0);
        assert_eq!(shown, VIDEO);
        assert!(more.is_empty());
    }

    #[test]
    fn narrow_windows_move_the_least_important_into_the_menu() {
        let avail = 260.0;
        let (shown, more) = fit_items(&VIDEO, avail);
        assert!(width(&shown) <= avail, "{shown:?}");
        // play and fullscreen stay; the volume slider and Folder go first
        for keep in [Play, Fullscreen, Prev, Next] {
            assert!(shown.contains(&keep), "{keep:?} in {shown:?}");
        }
        assert!(more.contains(&Volume) && more.contains(&Folder), "{more:?}");
        // nothing lost, both lists keep the bar order
        let mut all = [shown.clone(), more.clone()].concat();
        all.sort_by_key(|i| VIDEO.iter().position(|v| v == i));
        assert_eq!(all, VIDEO);
        assert!(shown.is_sorted_by_key(|i| VIDEO.iter().position(|v| v == i)));
        // no room at all: everything in the menu, never a scrollbar
        assert_eq!(fit_items(&VIDEO, 0.0).0, []);
    }
}

//! The playlist sidebar with thumbnails.

use super::*;

/// Build a playlist row label job that wraps onto up to two lines and
/// truncates cleanly with an ellipsis instead of clipping mid-character.
fn sidebar_label_job(name: &str, color: Color32, max_width: f32) -> egui::text::LayoutJob {
    let mut job = bidi::job(name, FontId::proportional(13.0), color);
    job.wrap = egui::text::TextWrapping {
        max_width: max_width.max(1.0),
        max_rows: 2,
        break_anywhere: true,
        overflow_character: Some('…'),
    };
    job
}

impl OnyxApp {
    pub(super) fn sidebar(&mut self, ui: &mut Ui) {
        // the header reads right to left in Persian: title right, close left
        let (row, rest) = if self.prefs.lang == Lang::Fa {
            (
                Layout::right_to_left(Align::Center),
                Layout::left_to_right(Align::Center),
            )
        } else {
            (
                Layout::left_to_right(Align::Center),
                Layout::right_to_left(Align::Center),
            )
        };
        let header = vec2(ui.available_width(), ui.spacing().interact_size.y);
        ui.allocate_ui_with_layout(header, row, |ui| {
            let heading = if self.playlist.is_empty() {
                self.t("playlist").to_string()
            } else {
                format!(
                    "{} · {}",
                    self.t("playlist"),
                    digits(self.prefs.lang, &self.playlist.len().to_string())
                )
            };
            ui.label(self.text(&heading, 15.0, Color32::WHITE));
            if self.playlist_loading {
                ui.spinner();
            }
            ui.with_layout(rest, |ui| {
                let close = self
                    .icons
                    .image("x", 16.0)
                    .map(egui::Button::image)
                    .unwrap_or_else(|| egui::Button::new("x"));
                let r = ui.add(close).on_hover_text(self.text(
                    self.t("hidePlaylist"),
                    13.0,
                    Color32::WHITE,
                ));
                r.widget_info(|| {
                    egui::WidgetInfo::labeled(
                        egui::Role::Button,
                        true,
                        tr(self.prefs.lang, "hidePlaylist"),
                    )
                });
                if r.clicked() {
                    self.prefs.show_sidebar = false;
                }
            });
        });
        ui.separator();
        let row_h = 54.0;
        let n = self.playlist.len();
        let mut scroll = egui::ScrollArea::vertical().auto_shrink(false);
        if self.scroll_to_current {
            self.scroll_to_current = false;
            let target = self.sidebar_sel as f32 * (row_h + ui.spacing().item_spacing.y);
            let view_h = ui.available_height();
            scroll = scroll.vertical_scroll_offset((target - view_h / 2.0).max(0.0));
        }
        let mut clicked = None;
        let mut wanted = Vec::new();
        let resp = scroll.show_rows(ui, row_h, n, |ui, range| {
            // queue thumbnails for visible rows plus a few neighbours
            let lo = range.start.saturating_sub(4);
            let hi = (range.end + 4).min(n);
            for p in &self.playlist[lo..hi] {
                if matches!(playlist::classify(p), Kind::Image | Kind::Animated) {
                    wanted.push(p.to_string_lossy().into_owned());
                }
            }
            for i in range {
                let path = self.playlist[i].clone();
                let key = path.to_string_lossy().into_owned();
                let current = self.index == Some(i);
                let selected = self.sidebar_focus && self.sidebar_sel == i;
                let (rect, r) =
                    ui.allocate_exact_size(vec2(ui.available_width(), row_h), Sense::click());
                let fill = if current {
                    ACCENT.gamma_multiply(0.24)
                } else if selected || r.hovered() {
                    Color32::from_white_alpha(16)
                } else {
                    Color32::TRANSPARENT
                };
                ui.painter().rect_filled(rect, 8.0, fill);
                if current {
                    let pill = Rect::from_min_size(
                        pos2(rect.min.x + 2.0, rect.min.y + 10.0),
                        vec2(3.0, row_h - 20.0),
                    );
                    ui.painter().rect_filled(pill, 1.5, ACCENT);
                }
                let thumb_rect = Rect::from_min_size(rect.min + vec2(8.0, 3.0), vec2(48.0, 48.0));
                let kind = playlist::classify(&path);
                if let Some(tex) = self.book.get(&key) {
                    let s = tex.size_vec2();
                    let fit =
                        Rect::from_center_size(thumb_rect.center(), s * (48.0 / s.x.max(s.y)));
                    ui.painter().image(
                        tex.id(),
                        fit,
                        Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                        Color32::WHITE,
                    );
                } else {
                    let icon = match kind {
                        Kind::Video => "clapperboard",
                        Kind::Audio => "music",
                        Kind::Animated => "image-play",
                        _ => "image",
                    };
                    if let Some(img) = self.icons.image(icon, 24.0) {
                        img.paint_at(
                            ui,
                            Rect::from_center_size(thumb_rect.center(), vec2(24.0, 24.0)),
                        );
                    }
                }
                // file names exactly as on disk (never digit-converted)
                let name = playlist_name(&path);
                let text_right = (rect.max.x - 8.0).max(thumb_rect.max.x + 8.0);
                let text_rect = Rect::from_min_max(
                    pos2(thumb_rect.max.x + 8.0, rect.min.y),
                    pos2(text_right, rect.max.y),
                );
                let galley = ui.painter().layout_job(sidebar_label_job(
                    &name,
                    if current {
                        Color32::WHITE
                    } else {
                        Color32::from_gray(200)
                    },
                    text_rect.width(),
                ));
                ui.painter().with_clip_rect(text_rect).galley(
                    pos2(text_rect.min.x, rect.center().y - galley.size().y / 2.0),
                    galley,
                    Color32::WHITE,
                );
                r.widget_info(|| {
                    egui::WidgetInfo::labeled(egui::Role::ListItem, true, name.clone())
                });
                let r = r.on_hover_text(self.text(&name, 13.0, Color32::WHITE));
                if r.clicked() {
                    clicked = Some(i);
                }
            }
        });
        // the window resized under the list (e.g. it fitted itself to a
        // photo after the first frame): bring the current file back into
        // view if the new height cut it off; a manual scroll stays put
        // otherwise
        let view_h = resp.inner_rect.height();
        if (view_h - self.sidebar_view_h).abs() > 1.0 {
            self.sidebar_view_h = view_h;
            let top = self.sidebar_sel as f32 * (row_h + ui.spacing().item_spacing.y);
            let shown = resp.state.clamped_offset().y;
            if top < shown || top + row_h > shown + view_h {
                self.scroll_to_current = true;
                ui.ctx().request_repaint();
            }
        }
        let fresh = self.book.to_queue(wanted.iter().map(String::as_str));
        self.thumbs.push(fresh);
        if resp.inner_rect.contains(
            ui.ctx()
                .input(|i| i.pointer.interact_pos().unwrap_or(Pos2::ZERO)),
        ) && ui.ctx().input(|i| i.pointer.any_pressed())
        {
            self.sidebar_focus = true;
        }
        if let Some(i) = clicked {
            self.sidebar_sel = i;
            self.play_index(i);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sidebar_label_wraps_two_rows_with_ellipsis() {
        let job = sidebar_label_job(
            "The.Pitt.S02E02.720p.WEB.DL.Duble.MyMoviz_2.mp4",
            Color32::WHITE,
            150.0,
        );
        assert_eq!(job.wrap.max_rows, 2);
        assert!(job.wrap.break_anywhere);
        assert_eq!(job.wrap.overflow_character, Some('…'));
        assert_eq!(job.wrap.max_width, 150.0);
        assert_eq!(
            sidebar_label_job("a.mp4", Color32::WHITE, 0.0)
                .wrap
                .max_width,
            1.0
        );
    }
}

//! Playlist navigation, libVLC playback and the per-frame polling of workers and the player.

use super::*;

impl OnyxApp {
    /// Open files/folders as a NEW playlist (Open with, Ctrl+O, folder button).
    pub(super) fn open_paths(&mut self, paths: &[PathBuf]) {
        let skipped = playlist::count_unsupported(paths);
        let list = playlist::build_playlist(paths);
        if list.is_empty() {
            self.toast(self.t("noMedia").to_string());
            return;
        }
        let start = playlist::start_index(paths, &list);
        self.playlist = list;
        self.index = None;
        self.failed.clear();
        self.rebuild_list();
        if skipped > 0 {
            self.toast(
                self.t("skipped")
                    .replace("{n}", &digits(self.prefs.lang, &skipped.to_string())),
            );
        }
        self.play_index(start);
    }

    /// Drag and drop: append to the current playlist, without duplicates.
    pub(super) fn append_paths(&mut self, paths: Vec<PathBuf>) {
        let skipped = playlist::count_unsupported(&paths);
        let key = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
        let mut existing: HashSet<PathBuf> = self.playlist.iter().map(|p| key(p)).collect();
        let fresh: Vec<PathBuf> = playlist::build_playlist(&paths)
            .into_iter()
            .filter(|p| existing.insert(key(p)))
            .collect();
        if fresh.is_empty() {
            return;
        }
        let was_empty = self.playlist.is_empty();
        self.playlist.extend(fresh);
        self.rebuild_list();
        if skipped > 0 {
            self.toast(
                self.t("skipped")
                    .replace("{n}", &digits(self.prefs.lang, &skipped.to_string())),
            );
        }
        if was_empty {
            self.play_index(0);
        }
    }

    pub(super) fn rebuild_list(&mut self) {
        self.book.reset_rows();
        self.thumbs.clear();
        self.book.forget_queued();
        self.scroll_to_current = true;
    }

    pub(super) fn play_index(&mut self, idx: usize) {
        let Some(path) = self.playlist.get(idx).cloned() else {
            return;
        };
        self.index = Some(idx);
        self.sidebar_sel = idx;
        self.scroll_to_current = true;
        let seq = self.attempts.begin();
        self.advance_at = None;
        // reset ALL per-file state: a photo must never show the last video's time
        self.zoom = 1.0;
        self.fit = Fit::Window;
        self.rotation = 0;
        self.pan = Vec2::ZERO;
        self.tall = false;
        self.sized_index = None;
        self.auto_fs = false;
        self.clicks.reset();
        self.speed_idx = 3;
        self.seek_drag = None;
        if !self.prefs.aspect_remember {
            self.prefs.aspect = Aspect::default();
        }
        self.stop_media();
        self.backdrop.clear();
        log::debug!("play #{idx}: {}", path.display());
        match playlist::classify(&path) {
            kind @ (Kind::Video | Kind::Audio) => self.play_media(&path, kind),
            kind @ (Kind::Image | Kind::Animated) => {
                self.view = View::Loading;
                let _ = self
                    .loader
                    .tx
                    .send((seq, path, kind == Kind::Animated, self.max_tex));
            }
            Kind::Unsupported => self.file_failed("unsupported"),
        }
    }

    pub(super) fn engine(&mut self, ctx: &egui::Context) -> Result<&mut Engine, String> {
        if self.engine.is_none() {
            let ctx = ctx.clone();
            let e = Engine::new(move || ctx.request_repaint());
            if let Err(err) = &e {
                log::error!("{err}");
            }
            self.engine = Some(e);
        }
        match self.engine.as_mut() {
            Some(Ok(e)) => Ok(e),
            Some(Err(e)) => Err(e.clone()),
            None => Err("libVLC unavailable".into()),
        }
    }

    pub(super) fn play_media(&mut self, path: &Path, kind: Kind) {
        let start_ms = self.resume.get(&path.to_string_lossy()).unwrap_or(0);
        let subs = if kind == Kind::Video {
            subtitles::sidecars(path)
        } else {
            Vec::new()
        };
        let sub_encoding = subtitles::encoding_for(&subs);
        self.hw_retried = false;
        self.media_progress = false;
        self.media_path = Some(path.to_path_buf());
        let opts = OpenOpts {
            start_ms,
            subs,
            sub_encoding,
            hw: self.prefs.hw_decode && kind == Kind::Video,
            light: kind == Kind::Video && self.light_active(),
        };
        if self.open_media(opts, kind) && start_ms > 0 {
            let at = fmt_time(start_ms, start_ms >= 3_600_000, self.prefs.lang);
            self.toast(self.t("resumedAt").replace("{time}", &at));
        }
    }

    /// Light mode: always, or Auto after this session dropped too many frames.
    pub(super) fn light_active(&self) -> bool {
        self.prefs.light == LightPref::Always
            || (self.prefs.light == LightPref::Auto && self.light_session)
    }

    /// (Re)open `media_path` with `opts`; false when it could not start.
    fn open_media(&mut self, opts: OpenOpts, kind: Kind) -> bool {
        let Some(path) = self.media_path.clone() else {
            return false;
        };
        let ctx = self.ctx.clone();
        let (vol, muted, rate) = (
            self.prefs.volume,
            self.prefs.muted,
            SPEED_STEPS[self.speed_idx],
        );
        let (mut max_w, mut max_h) = self.frame_cap(&ctx);
        if opts.light {
            max_w = max_w.min(lightmode::LIGHT_MAX_SIDE);
            max_h = max_h.min(lightmode::LIGHT_MAX_SIDE);
        }
        let output = self.output_for(kind);
        let r = self.engine(&ctx).and_then(|e| {
            e.set_output(output);
            e.set_max_size(max_w, max_h);
            e.play(&path, &opts)?;
            e.set_volume(vol);
            e.set_mute(muted);
            e.set_rate(rate);
            Ok(())
        });
        self.open = opts;
        self.drops.reset();
        self.perf = Perf::default();
        match r {
            Ok(()) => {
                self.media_active = true;
                self.view = View::Media { kind };
                true
            }
            Err(e) => {
                log::warn!("could not play {}: {e}", path.display());
                self.file_failed(&e);
                false
            }
        }
    }

    /// The largest video frame worth decoding into: the screen in physical
    /// pixels (fullscreen shows it 1:1; a window only ever needs less),
    /// within the GPU's texture limit. Unknown screen: 2560x1440.
    pub(super) fn frame_cap(&self, ctx: &egui::Context) -> (u32, u32) {
        let (monitor, ppp) = ctx.input(|i| {
            let v = i.viewport();
            (v.monitor_size, v.native_pixels_per_point.unwrap_or(1.0))
        });
        let (w, h) = monitor
            .map(|m| ((m.x * ppp).round() as u32, (m.y * ppp).round() as u32))
            .filter(|&(w, h)| w >= 320 && h >= 240)
            .unwrap_or((2560, 1440));
        (w.min(self.max_tex), h.min(self.max_tex))
    }

    /// Reopen the current file at the current position with changed options
    /// (light mode, a subtitle file, the software retry).
    pub(super) fn reopen(&mut self, change: impl FnOnce(&mut OpenOpts)) {
        let Some(kind) = self.kind() else { return };
        let pos = match &self.engine {
            Some(Ok(e)) if self.media_active => e.time(),
            _ => 0,
        };
        let mut opts = self.open.clone();
        opts.start_ms = pos;
        change(&mut opts);
        let progress = self.media_progress;
        self.open_media(opts, kind);
        self.media_progress = progress;
    }

    /// Store where the user is in the current file (resume next time).
    pub(super) fn remember_position(&mut self) {
        if let (Some(path), Some(Ok(e)), true) = (&self.media_path, &self.engine, self.media_active)
        {
            self.resume
                .record(&path.to_string_lossy(), e.time(), e.length());
        }
    }

    pub(super) fn stop_media(&mut self) {
        self.remember_position();
        if self.media_active
            && let Some(Ok(e)) = self.engine.as_mut()
        {
            e.stop();
        }
        self.media_active = false;
        self.video_size = [0, 0];
    }

    /// A file could not be played: error page, toast, then skip to the next
    /// file that has not failed. Handled once per play attempt.
    pub(super) fn file_failed(&mut self, why: &str) {
        if !self.attempts.claim_failure() {
            return;
        }
        let Some(idx) = self.index else { return };
        let name = self
            .playlist
            .get(idx)
            .map(|p| playlist_name(p))
            .unwrap_or_default();
        log::warn!("could not play {name}: {why}");
        self.failed.insert(idx);
        self.stop_media();
        self.view = View::Error(name.clone());
        if self.failed.len() >= self.playlist.len() {
            self.toast(self.t("allFailed").to_string());
            self.view = View::Welcome;
            return;
        }
        self.toast(self.t("corrupt").replace("{name}", &name));
        let now = self.ctx.input(|i| i.time);
        self.advance_at = Some((now + FAIL_ADVANCE_S, self.attempts.seq));
    }

    pub(super) fn media_ended(&mut self) {
        self.stop_media();
        if let Some(p) = &self.media_path {
            self.resume.forget(&p.to_string_lossy()); // played to the end
        }
        let Some(idx) = self.index else { return };
        if self.prefs.looping {
            self.play_index(idx);
        } else if idx + 1 < self.playlist.len() {
            self.next_file();
        } // loop off at the last file: stay there (manual Next/Prev still wrap)
    }

    pub(super) fn next_file(&mut self) {
        if !self.playlist.is_empty() {
            let i = self.index.map_or(0, |i| (i + 1) % self.playlist.len());
            self.play_index(i);
        }
    }

    pub(super) fn prev_file(&mut self) {
        if !self.playlist.is_empty() {
            let n = self.playlist.len();
            let i = self.index.map_or(0, |i| (i + n - 1) % n);
            self.play_index(i);
        }
    }

    pub(super) fn is_playing(&self) -> bool {
        match &self.view {
            View::Media { .. } => {
                matches!(&self.engine, Some(Ok(e)) if self.media_active && e.state() == vlc::State::Playing)
            }
            View::Anim { playing, .. } => *playing,
            _ => false,
        }
    }

    pub(super) fn toggle_play(&mut self, now: f64) {
        match &mut self.view {
            View::Media { .. } => {
                if let Some(Ok(e)) = &self.engine {
                    if !self.media_active {
                        return;
                    }
                    let playing = e.state() == vlc::State::Playing;
                    e.set_pause(playing);
                    if playing && self.auto_fs {
                        self.exit_fullscreen();
                    }
                }
            }
            View::Anim {
                playing, next_at, ..
            } => {
                *playing = !*playing;
                *next_at = now;
            }
            // Space on a photo steps to the next file, like a slideshow
            View::Image { .. } => self.next_file(),
            _ => {}
        }
    }

    pub(super) fn seek_by(&mut self, ms: i64) {
        if let Some(Ok(e)) = &self.engine
            && self.media_active
        {
            e.set_time((e.time() + ms).clamp(0, e.length().max(0)));
        }
    }

    pub(super) fn set_volume(&mut self, v: i32) {
        self.prefs.volume = v.clamp(0, 100);
        if let Some(Ok(e)) = &self.engine {
            e.set_volume(self.prefs.volume);
        }
    }

    pub(super) fn toggle_mute(&mut self) {
        self.prefs.muted = !self.prefs.muted;
        if let Some(Ok(e)) = &self.engine {
            e.set_mute(self.prefs.muted);
        }
    }

    pub(super) fn set_speed(&mut self, idx: usize) {
        self.speed_idx = idx.min(SPEED_STEPS.len() - 1);
        if let Some(Ok(e)) = &self.engine {
            e.set_rate(SPEED_STEPS[self.speed_idx]);
        }
    }

    pub(super) fn poll(&mut self, ctx: &egui::Context, now: f64) {
        // forwarded launches (single instance): merge the burst, open once
        while let Ok(paths) = self.ipc_rx.try_recv() {
            if let Some(merged) = self.batcher.add(&paths, now) {
                self.pending_open = Some((now + OPEN_DEBOUNCE_S, merged));
            }
            ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(ViewportCommand::Focus);
        }
        if let Some((at, _)) = &self.pending_open {
            if now >= *at {
                if let Some((_, paths)) = self.pending_open.take() {
                    self.open_paths(&paths);
                }
            } else {
                ctx.request_repaint_after(Duration::from_secs_f64(at - now));
            }
        }
        // decoded images
        while let Ok((seq, result)) = self.loader.rx.try_recv() {
            if !self.attempts.is_current(seq) {
                continue; // the user already moved on
            }
            match result {
                Ok(Decoded::Still(img)) => {
                    let size = [img.width() as usize, img.height() as usize];
                    let frosted = theme::frost(size[0], size[1], img.as_raw(), 64);
                    self.backdrop.set(ctx, frosted, now);
                    let tex = ctx.load_texture(
                        "photo",
                        ColorImage::from_rgba_unmultiplied(size, img.as_raw()),
                        TextureOptions::LINEAR,
                    );
                    self.tall = logic::is_tall_or_wide(size[0] as i64, size[1] as i64);
                    if self.tall {
                        self.fit = Fit::Width;
                    }
                    self.view = View::Image { tex, size };
                    self.size_window_to(ctx, size);
                }
                Ok(Decoded::Anim(frames)) => {
                    let size = [frames[0].0.width() as usize, frames[0].0.height() as usize];
                    let frosted = theme::frost(size[0], size[1], frames[0].0.as_raw(), 64);
                    self.backdrop.set(ctx, frosted, now);
                    let frames = frames
                        .into_iter()
                        .enumerate()
                        .map(|(i, (img, d))| {
                            let s = [img.width() as usize, img.height() as usize];
                            (
                                ctx.load_texture(
                                    format!("anim-{i}"),
                                    ColorImage::from_rgba_unmultiplied(s, img.as_raw()),
                                    TextureOptions::LINEAR,
                                ),
                                d,
                            )
                        })
                        .collect();
                    self.view = View::Anim {
                        frames,
                        size,
                        idx: 0,
                        next_at: now,
                        playing: true,
                    };
                    self.size_window_to(ctx, size);
                }
                Err(e) => self.file_failed(&e),
            }
        }
        // GIF frames
        if let View::Anim {
            frames,
            idx,
            next_at,
            playing,
            ..
        } = &mut self.view
            && *playing
        {
            if now >= *next_at {
                *idx = (*idx + 1) % frames.len();
                *next_at = now + frames[*idx].1.as_secs_f64();
            }
            ctx.request_repaint_after(Duration::from_secs_f64((*next_at - now).max(0.005)));
        }
        // thumbnails
        while let Ok((path, r)) = self.thumbs.rx.try_recv() {
            match r {
                Ok(img) => {
                    let s = [img.width() as usize, img.height() as usize];
                    let tex = ctx.load_texture(
                        format!("thumb:{path}"),
                        ColorImage::from_rgba_unmultiplied(s, img.as_raw()),
                        TextureOptions::LINEAR,
                    );
                    self.book.loaded(&path, tex);
                }
                Err(e) => {
                    log::debug!("no thumbnail for {path}: {e}");
                    self.book.load_failed(&path);
                }
            }
        }
        // libVLC: frames, state, end of file, failures
        if self.media_active
            && let Some(Ok(e)) = &self.engine
        {
            // native output: libVLC shows the frames itself; the clock and
            // its statistics are all the UI follows (smoke report)
            if self.perf.first.is_none()
                && matches!(e.output(), vlc::Output::Native(_))
                && let Some((shown, _)) = e.frame_stats()
                && shown > 0
                && e.time() > 0
            {
                self.perf.first = Some((now, e.time(), shown));
            }
            if let Some(f) = e.take_frame() {
                self.video_size = [f.width, f.height];
                // the frost behind the bar: none in light mode or while the
                // bar is hidden; a slow refresh while the film runs (it is a
                // blur, nobody sees it lag) so playback never waits for it
                let every = if e.state() == vlc::State::Playing {
                    1.0
                } else {
                    theme::Backdrop::REFRESH_S
                };
                if self.light_active() {
                    self.backdrop.clear(); // light mode: no frosting work
                } else if !self.controls_hidden && now - self.backdrop.updated_at >= every {
                    let img = theme::frost(f.width, f.height, f.rgba(), 64);
                    self.backdrop.set(ctx, img, now);
                }
                // the frame's pixels move into the texture (no copy); same
                // size = an update of the existing GPU texture, not a new one
                // (wgpu would otherwise create a texture + bind group per frame)
                let img = ColorImage::new([f.width, f.height], f.pixels);
                match &mut self.video_tex {
                    Some(t) if t.size() == [f.width, f.height] => {
                        t.set_partial([0, 0], img, TextureOptions::LINEAR)
                    }
                    Some(t) => t.set(img, TextureOptions::LINEAR),
                    None => {
                        self.video_tex =
                            Some(ctx.load_texture("video", img, TextureOptions::LINEAR))
                    }
                }
                self.perf.uploaded += 1;
                if self.perf.first.is_none() {
                    let shown = e.frame_stats().map_or(0, |s| s.0);
                    self.perf.first = Some((now, e.time(), shown));
                }
            }
            e.attach_subs();
            let (state, (sw, sh), stats) = (e.state(), e.source_size(), e.frame_stats());
            self.media_progress |= self.video_size[0] > 0 || e.time() > 0 || e.length() > 0;
            self.video_aspect = if sw > 0 {
                (sw, sh)
            } else {
                (self.video_size[0] as u32, self.video_size[1] as u32)
            };
            if self.sized_index != self.index && sw > 0 {
                self.size_window_to(ctx, [sw as usize, sh as usize]);
            }
            let dropping = self.kind() == Some(Kind::Video)
                && self.prefs.light == LightPref::Auto
                && !self.light_session
                && stats.is_some_and(|(shown, lost)| self.drops.feed(now, shown, lost));
            let broken =
                state == vlc::State::Error || (state == vlc::State::Ended && !self.media_progress);
            match state {
                // hardware decoding failed: one retry in software
                _ if broken && self.open.hw && !self.hw_retried => {
                    log::warn!("hardware decoding failed, retrying in software");
                    self.hw_retried = true;
                    self.reopen(|o| o.hw = false);
                }
                vlc::State::Error => {
                    let why = "libVLC reported an error".to_string();
                    self.file_failed(&why);
                }
                // libVLC "plays" many broken files to an instant end: that is a failure too
                vlc::State::Ended if !self.media_progress => {
                    self.file_failed("nothing in the file could be played")
                }
                _ if dropping => {
                    log::warn!("frames dropped: light mode for this session");
                    self.light_session = true;
                    self.reopen(|o| o.light = true);
                    self.toast(self.t("lightOn").to_string());
                }
                vlc::State::Ended => self.media_ended(),
                _ => ctx.request_repaint_after(Duration::from_millis(250)),
            }
        }
        // the pending skip after a failure (unless the user picked something else)
        if let Some((at, seq)) = self.advance_at {
            if now >= at {
                self.advance_at = None;
                if self.attempts.is_current(seq)
                    && let Some(next) = logic::next_unfailed(
                        self.index.map_or(-1, |i| i as i64),
                        self.playlist.len(),
                        &self.failed,
                    )
                {
                    self.play_index(next);
                }
            } else {
                ctx.request_repaint_after(Duration::from_secs_f64(at - now));
            }
        }
        if let Some((_, until)) = &self.toast {
            if now >= *until {
                self.toast = None;
            } else {
                ctx.request_repaint_after(Duration::from_secs_f64(until - now));
            }
        }
    }

    /// Resize the window to the media's native size (capped at 90% of the
    /// screen), once per file, never while maximized or fullscreen.
    pub(super) fn size_window_to(&mut self, ctx: &egui::Context, size: [usize; 2]) {
        self.sized_index = self.index;
        let (maximized, monitor) = ctx.input(|i| {
            (
                i.viewport().maximized.unwrap_or(false),
                i.viewport().monitor_size,
            )
        });
        if self.fullscreen || maximized || size[0] == 0 {
            return;
        }
        let Some(monitor) = monitor else { return };
        let (w, h) = if self.tall {
            ((size[0] as f32).min(720.0) as i64, (monitor.y * 0.9) as i64)
        } else {
            logic::fit_size(
                size[0] as i64,
                size[1] as i64,
                monitor.x as f64,
                monitor.y as f64 - 80.0,
            )
        };
        let side = if self.prefs.show_sidebar { 240.0 } else { 0.0 };
        // never so small that the bar has to put much into its ⋯ menu
        let target = vec2(w as f32 + side, h as f32 + 44.0)
            .max(vec2(760.0, 460.0))
            .min(monitor * 0.95);
        ctx.send_viewport_cmd(ViewportCommand::InnerSize(target));
    }

    /// Step to the next audio track (B).
    pub(super) fn cycle_audio(&mut self) {
        let Some(Ok(e)) = &self.engine else { return };
        // id -1 ("Disable") is not a track to cycle to
        let tracks: Vec<_> = e.audio_tracks().into_iter().filter(|t| t.id >= 0).collect();
        if tracks.len() < 2 {
            self.toast(self.t("audioNone").to_string());
            return;
        }
        let t = next_track(&tracks, e.audio_track()).clone();
        e.set_audio_track(t.id);
        self.track_toast("audioTrack", &t.name);
    }

    /// Step to the next subtitle track, "off" included (V).
    pub(super) fn cycle_subs(&mut self) {
        let Some(Ok(e)) = &self.engine else { return };
        let tracks = e.sub_tracks(); // libVLC lists "Disable" (-1) first
        if tracks.len() < 2 {
            self.toast(self.t("subNone").to_string());
            return;
        }
        let t = next_track(&tracks, e.sub_track()).clone();
        e.set_sub_track(t.id);
        let name = if t.id < 0 {
            self.t("subOff").to_string()
        } else {
            t.name
        };
        self.track_toast("subtitles", &name);
    }

    fn track_toast(&mut self, kind: &'static str, name: &str) {
        let msg = self
            .t("trackNow")
            .replace("{kind}", self.t(kind))
            .replace("{name}", name);
        self.toast(msg);
    }

    /// Subtitles earlier (G, -100 ms) or later (H, +100 ms).
    pub(super) fn sub_delay_by(&mut self, ms: i64) {
        let Some(Ok(e)) = &self.engine else { return };
        let d = e.sub_delay() + ms;
        e.set_sub_delay(d);
        let msg = self
            .t("subDelay")
            .replace("{ms}", &digits(self.prefs.lang, &format!("{d:+}")));
        self.toast(msg);
    }

    /// Pick a subtitle file and show it (the video reopens where it was).
    pub(super) fn load_subtitle_dialog(&mut self) {
        let mut dlg = rfd::FileDialog::new()
            .set_title(self.t("subLoad"))
            .add_filter("Subtitles", subtitles::SUB_EXTS);
        if let Some(dir) = self.media_path.as_ref().and_then(|p| p.parent()) {
            dlg = dlg.set_directory(dir);
        }
        let Some(file) = dlg.pick_file() else { return };
        self.reopen(|o| {
            o.subs.retain(|s| s != &file);
            o.subs.insert(0, file);
            o.sub_encoding = subtitles::encoding_for(&o.subs);
        });
    }
}

/// The track after `current` (wrapping); the first one when `current` is unknown.
pub(super) fn next_track(tracks: &[vlc::Track], current: i32) -> &vlc::Track {
    let i = tracks.iter().position(|t| t.id == current);
    &tracks[i.map_or(0, |i| (i + 1) % tracks.len())]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cycles_tracks() {
        let t = |id| vlc::Track {
            id,
            name: id.to_string(),
        };
        let list = [t(-1), t(3), t(5)];
        assert_eq!(next_track(&list, -1).id, 3);
        assert_eq!(next_track(&list, 3).id, 5);
        assert_eq!(next_track(&list, 5).id, -1);
        assert_eq!(next_track(&list, 42).id, -1);
    }
}

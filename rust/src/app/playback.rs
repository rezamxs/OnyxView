//! Playlist navigation, libVLC playback and the per-frame polling of workers and the player.

use super::*;

impl OnyxApp {
    /// Open files/folders as a NEW playlist (Open with, Ctrl+O, folder button).
    pub(super) fn open_paths(&mut self, paths: &[String]) {
        let paths: Vec<PathBuf> = paths.iter().map(PathBuf::from).collect();
        let skipped = playlist::count_unsupported(&paths);
        let list = playlist::build_playlist(&paths);
        if list.is_empty() {
            self.toast(self.t("noMedia").to_string());
            return;
        }
        let start = playlist::start_index(&paths, &list);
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
        let ctx = self.ctx.clone();
        let (vol, muted) = (self.prefs.volume, self.prefs.muted);
        let r = self.engine(&ctx).and_then(|e| {
            e.play(path)?;
            e.set_volume(vol);
            e.set_mute(muted);
            e.set_rate(1.0);
            Ok(())
        });
        match r {
            Ok(()) => {
                self.media_active = true;
                self.media_progress = false;
                self.view = View::Media { kind };
            }
            Err(e) => {
                log::warn!("could not play {}: {e}", path.display());
                self.file_failed(&e);
            }
        }
    }

    pub(super) fn stop_media(&mut self) {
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
            if let Some(f) = e.take_frame() {
                let img = ColorImage::from_rgba_premultiplied([f.width, f.height], &f.rgba);
                match &mut self.video_tex {
                    Some(t) => t.set(img, TextureOptions::LINEAR),
                    None => {
                        self.video_tex =
                            Some(ctx.load_texture("video", img, TextureOptions::LINEAR))
                    }
                }
                self.video_size = [f.width, f.height];
            }
            let (state, (sw, sh)) = (e.state(), e.source_size());
            self.media_progress |= self.video_size[0] > 0 || e.time() > 0 || e.length() > 0;
            self.video_aspect = if sw > 0 {
                (sw, sh)
            } else {
                (self.video_size[0] as u32, self.video_size[1] as u32)
            };
            if self.sized_index != self.index && sw > 0 {
                self.size_window_to(ctx, [sw as usize, sh as usize]);
            }
            match state {
                vlc::State::Error => {
                    let why = "libVLC reported an error".to_string();
                    self.file_failed(&why);
                }
                // libVLC "plays" many broken files to an instant end: that is a failure too
                vlc::State::Ended if !self.media_progress => {
                    self.file_failed("nothing in the file could be played")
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
        // never so small that the toolbar and the control bar stop fitting
        let target = vec2(w as f32 + side, h as f32 + 44.0)
            .max(vec2(760.0, 460.0))
            .min(monitor * 0.95);
        ctx.send_viewport_cmd(ViewportCommand::InnerSize(target));
    }
}

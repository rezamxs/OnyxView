//! Playlist navigation, libVLC playback and the per-frame polling of workers and the player.

use super::*;

/// Whether a playback attempt has produced real progress (frame decoded or
/// time moved past its start offset). Used after `reopen()` so an immediate
/// `Ended` without new progress is treated as an error rather than finishing
/// the file and wiping its resume position.
pub(super) fn has_new_progress(
    start_ms: i64,
    time_ms: i64,
    len_ms: i64,
    video_w: usize,
    displayed: i64,
) -> bool {
    if video_w > 0 || displayed > 0 {
        return true;
    }
    if start_ms > 0 {
        time_ms > start_ms.saturating_add(100)
    } else {
        time_ms > 0 || len_ms > 0
    }
}

/// Target seek position in ms; `None` when duration is unknown so seeking
/// never clamps back to 0.
pub(super) fn seek_target(pos_ms: i64, delta_ms: i64, len_ms: i64) -> Option<i64> {
    if len_ms <= 0 {
        return None;
    }
    Some(pos_ms.saturating_add(delta_ms).clamp(0, len_ms))
}

impl OnyxApp {
    /// Open files/folders as a NEW playlist without blocking the UI thread.
    /// Supported direct files appear immediately with a loading state while
    /// `FsWorker` expands folders, sorts naturally and computes canonical keys.
    pub(super) fn open_paths(&mut self, paths: &[PathBuf]) {
        let t0 = std::time::Instant::now();
        self.playlist_seq = self.playlist_seq.wrapping_add(1);
        let seq = self.playlist_seq;
        // Show the first direct supported file right away (pure string check, zero syscalls).
        let immediate: Vec<PathBuf> = paths
            .iter()
            .filter(|p| playlist::classify(p) != Kind::Unsupported)
            .cloned()
            .collect();
        self.playlist_loading = true;
        if !immediate.is_empty() {
            self.playlist = immediate;
            self.playlist_keys.clear();
            self.index = Some(0);
            self.sidebar_sel = 0;
            self.failed.clear();
            self.rebuild_list();
            self.view = View::Loading;
        }
        let _ = self.fs_worker.tx.send(FsJob::BuildPlaylist {
            seq,
            paths: paths.to_vec(),
            replace: true,
            existing_keys: HashSet::new(),
        });
        log::debug!(
            "open_paths enqueued {} item(s) in {:.2} ms",
            paths.len(),
            t0.elapsed().as_secs_f64() * 1000.0
        );
    }

    /// Drag and drop: append supported direct paths immediately (zero syscalls),
    /// then let `FsWorker` expand folders and deduplicate canonically off-thread.
    pub(super) fn append_paths(&mut self, paths: Vec<PathBuf>) {
        if paths.is_empty() {
            return;
        }
        let t0 = std::time::Instant::now();
        self.playlist_seq = self.playlist_seq.wrapping_add(1);
        let seq = self.playlist_seq;
        let _ = self.fs_worker.tx.send(FsJob::BuildPlaylist {
            seq,
            paths,
            replace: false,
            existing_keys: self.playlist_keys.clone(),
        });
        log::debug!(
            "append_paths enqueued in {:.2} ms",
            t0.elapsed().as_secs_f64() * 1000.0
        );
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
        self.current_file_size = None;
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
        self.pending_media = None;
        self.stop_media_async();
        self.backdrop.clear();
        log::debug!("play #{idx}: {}", path.display());
        match playlist::classify(&path) {
            kind @ (Kind::Video | Kind::Audio) => {
                self.view = View::Loading;
                let _ = self.fs_worker.tx.send(FsJob::PrepMedia {
                    seq,
                    path,
                    is_video: kind == Kind::Video,
                });
            }
            kind @ (Kind::Image | Kind::Animated) => {
                self.view = View::Loading;
                let _ = self.fs_worker.tx.send(FsJob::PrepMedia {
                    seq,
                    path: path.clone(),
                    is_video: false,
                });
                let _ = self
                    .loader
                    .tx
                    .send((seq, path, kind == Kind::Animated, self.max_tex));
            }
            Kind::Unsupported => self.file_failed("unsupported"),
        }
    }

    /// Ensure libVLC is initialized without blocking the UI thread.
    fn start_engine_init(&mut self, ctx: &egui::Context) {
        if self.engine.is_some() || self.engine_busy.is_some() {
            return;
        }
        let ctx = ctx.clone();
        let (tx, rx) = channel();
        std::thread::Builder::new()
            .name("vlc-init".into())
            .spawn(move || {
                let e = Engine::new(move || ctx.request_repaint());
                if let Err(err) = &e {
                    log::error!("{err}");
                }
                let _ = tx.send(e);
            })
            .ok();
        self.engine_busy = Some(rx);
    }

    /// Start opening a video/audio file using precomputed sidecars/encoding.
    /// If libVLC is still initializing or stopping the previous file, queues
    /// it in `pending_media` so the UI thread never blocks.
    fn start_media_prepared(
        &mut self,
        seq: u64,
        path: PathBuf,
        kind: Kind,
        subs: Vec<PathBuf>,
        sub_encoding: Option<&'static str>,
    ) {
        let start_ms = self.resume.get(&path.to_string_lossy()).unwrap_or(0);
        self.hw_retried = false;
        self.media_progress = false;
        self.media_path = Some(path.clone());
        let opts = OpenOpts {
            start_ms,
            subs,
            sub_encoding,
            hw: self.prefs.hw_decode && kind == Kind::Video,
            light: kind == Kind::Video && self.light_active(),
        };
        if self.engine_busy.is_some() {
            self.pending_media = Some((seq, path, kind, opts));
            return;
        }
        if self.engine.is_none() {
            self.pending_media = Some((seq, path, kind, opts));
            let ctx = self.ctx.clone();
            self.start_engine_init(&ctx);
            return;
        }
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
        let r = match self.engine.as_mut() {
            Some(Ok(e)) => {
                e.set_output(output);
                e.set_max_size(max_w, max_h);
                e.play(&path, &opts).map(|()| {
                    e.set_volume(vol);
                    e.set_mute(muted);
                    e.set_rate(rate);
                })
            }
            Some(Err(err)) => Err(err.clone()),
            None => Err("libVLC unavailable".into()),
        };
        self.open = opts;
        self.drops.reset();
        self.perf = Perf::default();
        self.media_progress = false;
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
    /// (light mode, a subtitle file, the software retry). Never restores
    /// `media_progress`: an immediate `Ended` with no new progress is treated
    /// as an error instead of wiping the saved resume position.
    pub(super) fn reopen(&mut self, change: impl FnOnce(&mut OpenOpts)) {
        let Some(kind) = self.kind() else { return };
        let pos = match &self.engine {
            Some(Ok(e)) if self.media_active => e.time(),
            _ => 0,
        };
        let mut opts = self.open.clone();
        opts.start_ms = pos;
        change(&mut opts);
        let _ok = self.open_media(opts, kind);
    }

    /// Store where the user is in the current file (resume next time).
    pub(super) fn remember_position(&mut self) {
        if let (Some(path), Some(Ok(e)), true) = (&self.media_path, &self.engine, self.media_active)
        {
            self.resume
                .record(&path.to_string_lossy(), e.time(), e.length());
        }
    }

    /// Stop libVLC off the UI thread so switching files never freezes the app.
    pub(super) fn stop_media_async(&mut self) {
        self.remember_position();
        if let Some(Ok(host)) = self.video_host.as_mut() {
            host.hide();
        }
        self.media_active = false;
        self.video_size = [0, 0];
        if self.engine_busy.is_some() {
            return;
        }
        if matches!(&self.engine, Some(Ok(_)))
            && let Some(Ok(mut e)) = self.engine.take()
        {
            let ctx = self.ctx.clone();
            let (tx, rx) = channel();
            std::thread::Builder::new()
                .name("vlc-stop".into())
                .spawn(move || {
                    e.stop();
                    let _ = tx.send(Ok(e));
                    ctx.request_repaint();
                })
                .ok();
            self.engine_busy = Some(rx);
        }
    }

    /// Synchronous stop used only on shutdown (`on_exit`).
    pub(super) fn stop_media_sync(&mut self) {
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
        self.stop_media_async();
        self.view = View::Error(name.clone());
        if self.failed.len() >= self.playlist.len() {
            self.toast(self.t("allFailed").to_string());
            self.view = View::Welcome;
            return;
        }
        let msg = if why.contains("HEIC/AVIF not supported") {
            self.t("heifMissing").to_string()
        } else {
            self.t("corrupt").replace("{name}", &name)
        };
        self.toast(msg);
        let now = self.ctx.input(|i| i.time);
        self.advance_at = Some((now + FAIL_ADVANCE_S, self.attempts.seq));
    }

    pub(super) fn media_ended(&mut self) {
        self.stop_media_async();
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
                    if playing {
                        if self.auto_fs {
                            self.exit_fullscreen();
                        }
                    } else {
                        self.hide_controls_now(now);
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
            && let Some(target) = seek_target(e.time(), ms, e.length())
        {
            e.set_time(target);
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
        // background filesystem work (playlist scans, dedup keys, media prep)
        while let Ok(res) = self.fs_worker.rx.try_recv() {
            match res {
                FsResult::Playlist {
                    seq,
                    replace,
                    list,
                    keys,
                    start,
                    skipped,
                    elapsed_ms,
                } => {
                    log::debug!(
                        "playlist ready (replace={replace}, {} item(s), {elapsed_ms} ms)",
                        list.len()
                    );
                    if replace && seq != self.playlist_seq {
                        continue; // superseded by a newer open
                    }
                    if replace {
                        self.playlist_loading = false;
                        if list.is_empty() {
                            self.playlist.clear();
                            self.playlist_keys.clear();
                            self.index = None;
                            self.view = View::Welcome;
                            self.toast(self.t("noMedia").to_string());
                            continue;
                        }
                        self.playlist = list;
                        self.playlist_keys = keys.into_iter().collect();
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
                    } else {
                        let was_empty = self.playlist.is_empty();
                        let mut added = false;
                        for (p, k) in list.into_iter().zip(keys) {
                            if self.playlist_keys.insert(k) {
                                self.playlist.push(p);
                                added = true;
                            }
                        }
                        if skipped > 0 {
                            self.toast(
                                self.t("skipped")
                                    .replace("{n}", &digits(self.prefs.lang, &skipped.to_string())),
                            );
                        }
                        if added {
                            self.rebuild_list();
                            if was_empty {
                                self.play_index(0);
                            }
                        }
                    }
                }
                FsResult::MediaPrep {
                    seq,
                    path,
                    subs,
                    sub_encoding,
                    file_size,
                    elapsed_ms,
                } => {
                    if !self.attempts.is_current(seq) {
                        continue;
                    }
                    log::debug!("media prep ready ({elapsed_ms} ms, {} sub(s))", subs.len());
                    self.current_file_size = file_size;
                    let kind = playlist::classify(&path);
                    if matches!(kind, Kind::Video | Kind::Audio) {
                        self.start_media_prepared(seq, path, kind, subs, sub_encoding);
                    }
                }
            }
        }
        // async libVLC init / stop finished
        if let Some(rx) = &self.engine_busy
            && let Ok(res) = rx.try_recv()
        {
            self.engine_busy = None;
            self.engine = Some(res);
            if let Some((seq, path, kind, opts)) = self.pending_media.take()
                && self.attempts.is_current(seq)
            {
                let start_ms = opts.start_ms;
                self.media_path = Some(path);
                if self.open_media(opts, kind) && start_ms > 0 {
                    let at = fmt_time(start_ms, start_ms >= 3_600_000, self.prefs.lang);
                    self.toast(self.t("resumedAt").replace("{time}", &at));
                }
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
            let displayed = stats.map_or(0, |s| s.0);
            self.media_progress |= has_new_progress(
                self.open.start_ms,
                e.time(),
                e.length(),
                self.video_size[0],
                displayed,
            );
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

    #[test]
    fn seek_target_ignores_unknown_length() {
        assert_eq!(seek_target(12_000, 5_000, 0), None);
        assert_eq!(seek_target(12_000, -5_000, -1), None);
        assert_eq!(seek_target(12_000, 5_000, 60_000), Some(17_000));
        assert_eq!(seek_target(2_000, -5_000, 60_000), Some(0));
        assert_eq!(seek_target(58_000, 5_000, 60_000), Some(60_000));
    }

    #[test]
    fn reopen_requires_new_progress_before_counting_as_ended() {
        // Fresh open at 0: length or time > 0 counts.
        assert!(!has_new_progress(0, 0, 0, 0, 0));
        assert!(has_new_progress(0, 0, 5000, 0, 0));
        // Reopen at 30 s: stale length or time == 30 s does NOT count as progress.
        assert!(!has_new_progress(30_000, 30_000, 120_000, 0, 0));
        assert!(has_new_progress(30_000, 30_500, 120_000, 0, 0));
        assert!(has_new_progress(30_000, 30_000, 120_000, 1280, 0));
        assert!(has_new_progress(30_000, 30_000, 120_000, 0, 1));
    }

    #[test]
    fn fs_worker_enqueue_returns_under_100ms_on_large_folder() {
        let dir = tempfile::tempdir().expect("tmp");
        let mut paths = Vec::new();
        for i in 0..500 {
            let p = dir.path().join(format!("img_{i:04}.png"));
            std::fs::write(&p, b"x").expect("write");
            paths.push(p);
        }
        let ctx = egui::Context::default();
        let worker = FsWorker::new(ctx);
        let t0 = std::time::Instant::now();
        worker
            .tx
            .send(FsJob::BuildPlaylist {
                seq: 1,
                paths: vec![paths[0].clone()],
                replace: true,
                existing_keys: HashSet::new(),
            })
            .expect("send");
        let enqueue_ms = t0.elapsed().as_millis();
        assert!(
            enqueue_ms < 100,
            "enqueue must be non-blocking (<100 ms), took {enqueue_ms} ms"
        );
        match worker
            .rx
            .recv_timeout(Duration::from_secs(10))
            .expect("worker result")
        {
            FsResult::Playlist { list, .. } => assert_eq!(list.len(), 500),
            FsResult::MediaPrep { .. } => panic!("unexpected MediaPrep"),
        }
    }
}

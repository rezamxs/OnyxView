//! Background workers (image decoding, thumbnails) and the icon set.

use super::*;

/// Background work that must never run on the UI thread when adding files or
/// switching media: folder scanning, canonical dedup keys, subtitle discovery
/// and file metadata lookup.
pub(super) enum FsJob {
    BuildPlaylist {
        seq: u64,
        paths: Vec<PathBuf>,
        replace: bool,
        existing_keys: HashSet<String>,
    },
    PrepMedia {
        seq: u64,
        path: PathBuf,
        is_video: bool,
    },
}

pub(super) enum FsResult {
    Playlist {
        seq: u64,
        replace: bool,
        list: Vec<PathBuf>,
        keys: Vec<String>,
        start: usize,
        skipped: usize,
        elapsed_ms: u128,
    },
    MediaPrep {
        seq: u64,
        path: PathBuf,
        subs: Vec<PathBuf>,
        sub_encoding: Option<&'static str>,
        file_size: Option<u64>,
        elapsed_ms: u128,
    },
}

pub(super) struct FsWorker {
    pub(super) tx: Sender<FsJob>,
    pub(super) rx: Receiver<FsResult>,
}

impl FsWorker {
    pub(super) fn new(ctx: egui::Context) -> Self {
        let (tx, jobs) = channel::<FsJob>();
        let (done, rx) = channel::<FsResult>();
        std::thread::Builder::new()
            .name("fs-worker".into())
            .spawn(move || {
                while let Ok(job) = jobs.recv() {
                    let t0 = std::time::Instant::now();
                    let res = match job {
                        FsJob::BuildPlaylist {
                            seq,
                            paths,
                            replace,
                            existing_keys,
                        } => {
                            let skipped = playlist::count_unsupported(&paths);
                            let built = playlist::build_playlist(&paths);
                            let (list, keys, start) = if replace {
                                let start = playlist::start_index(&paths, &built);
                                let keys =
                                    built.iter().map(|p| playlist::resolved_key(p)).collect();
                                (built, keys, start)
                            } else {
                                let mut seen = existing_keys;
                                let mut list = Vec::new();
                                let mut keys = Vec::new();
                                for p in built {
                                    let k = playlist::resolved_key(&p);
                                    if seen.insert(k.clone()) {
                                        list.push(p);
                                        keys.push(k);
                                    }
                                }
                                (list, keys, 0)
                            };
                            FsResult::Playlist {
                                seq,
                                replace,
                                list,
                                keys,
                                start,
                                skipped,
                                elapsed_ms: t0.elapsed().as_millis(),
                            }
                        }
                        FsJob::PrepMedia {
                            seq,
                            path,
                            is_video,
                        } => {
                            let file_size = std::fs::metadata(&path).ok().map(|m| m.len());
                            let subs = if is_video {
                                subtitles::sidecars(&path)
                            } else {
                                Vec::new()
                            };
                            let sub_encoding = subtitles::encoding_for(&subs);
                            FsResult::MediaPrep {
                                seq,
                                path,
                                subs,
                                sub_encoding,
                                file_size,
                                elapsed_ms: t0.elapsed().as_millis(),
                            }
                        }
                    };
                    if done.send(res).is_err() {
                        return;
                    }
                    ctx.request_repaint();
                }
            })
            .ok();
        Self { tx, rx }
    }
}

/// Decodes images on a worker thread; results carry the attempt number so a
/// late result for a file the user already left is dropped.
pub(super) struct Loader {
    pub(super) tx: Sender<(u64, PathBuf, bool, u32)>,
    pub(super) rx: Receiver<(u64, Result<Decoded, String>)>,
}

impl Loader {
    pub(super) fn new(ctx: egui::Context) -> Self {
        let (tx, jobs) = channel::<(u64, PathBuf, bool, u32)>();
        let (done, rx) = channel();
        std::thread::Builder::new()
            .name("image-loader".into())
            .spawn(move || {
                while let Ok(mut job) = jobs.recv() {
                    while let Ok(newer) = jobs.try_recv() {
                        job = newer; // only the newest request matters
                    }
                    let (seq, path, animated, max_side) = job;
                    let r = std::panic::catch_unwind(|| media::decode(&path, animated, max_side))
                        .unwrap_or_else(|_| Err("the decoder crashed on this file".into()));
                    if done.send((seq, r)).is_err() {
                        return;
                    }
                    ctx.request_repaint();
                }
            })
            .ok();
        Self { tx, rx }
    }
}

/// Two background threads making sidebar thumbnails, newest request first.
pub(super) struct Thumbs {
    queue: Arc<(Mutex<VecDeque<String>>, Condvar)>,
    pub(super) rx: Receiver<(String, Result<image::RgbaImage, String>)>,
}

impl Thumbs {
    pub(super) fn new(ctx: egui::Context) -> Self {
        let queue: Arc<(Mutex<VecDeque<String>>, Condvar)> = Arc::default();
        let (tx, rx) = channel();
        for i in 0..2 {
            let (q, tx, ctx) = (queue.clone(), tx.clone(), ctx.clone());
            std::thread::Builder::new()
                .name(format!("thumbs-{i}"))
                .spawn(move || {
                    loop {
                        let path = {
                            let (lock, cv) = &*q;
                            let mut g = lock.lock().unwrap_or_else(|e| e.into_inner());
                            loop {
                                if let Some(p) = g.pop_front() {
                                    break p;
                                }
                                g = cv.wait(g).unwrap_or_else(|e| e.into_inner());
                            }
                        };
                        let r = std::panic::catch_unwind(|| {
                            media::thumbnail(Path::new(&path), THUMB_PX)
                        })
                        .unwrap_or_else(|_| Err("thumbnail decoder crashed".into()));
                        if tx.send((path, r)).is_err() {
                            return;
                        }
                        ctx.request_repaint();
                    }
                })
                .ok();
        }
        Self { queue, rx }
    }
    pub(super) fn push(&self, paths: Vec<String>) {
        if paths.is_empty() {
            return;
        }
        let (lock, cv) = &*self.queue;
        lock.lock().unwrap_or_else(|e| e.into_inner()).extend(paths);
        cv.notify_all();
    }
    /// Drop work that has not started (rows scrolled away / list rebuilt).
    pub(super) fn clear(&self) {
        self.queue
            .0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
    }
}

pub(super) struct Icons(std::collections::HashMap<&'static str, TextureHandle>);

macro_rules! icon_files {
    ($($name:literal),*) => { &[$(($name, include_bytes!(concat!("../../assets/icons/", $name, ".svg")))),*] };
}
/// Lucide icons (ISC licence), in rust/assets/icons.
const ICONS: &[(&str, &[u8])] = icon_files!(
    "play",
    "pause",
    "skip-back",
    "skip-forward",
    "volume-2",
    "volume-x",
    "repeat",
    "crop",
    "maximize",
    "minimize",
    "x",
    "image",
    "image-play",
    "clapperboard",
    "music",
    "list",
    "folder-open",
    "folder",
    "zoom-in",
    "zoom-out",
    "fit",
    "move-horizontal",
    "scan",
    "rotate-ccw",
    "panel-bottom",
    "eye-off",
    "languages",
    "settings",
    "captions",
    "audio-lines",
    "ellipsis"
);

impl Icons {
    pub(super) fn load(ctx: &egui::Context) -> Self {
        let mut map = std::collections::HashMap::new();
        for (name, svg) in ICONS {
            let Ok(tree) = resvg::usvg::Tree::from_data(svg, &Default::default()) else {
                continue;
            };
            // 3x the 24 px design: crisp at 18-20 px on 150 % / 200 % displays
            let Some(mut pm) = resvg::tiny_skia::Pixmap::new(72, 72) else {
                continue;
            };
            resvg::render(
                &tree,
                resvg::tiny_skia::Transform::from_scale(3.0, 3.0),
                &mut pm.as_mut(),
            );
            let img = ColorImage::from_rgba_premultiplied([72, 72], pm.data());
            map.insert(
                *name,
                ctx.load_texture(format!("icon-{name}"), img, TextureOptions::LINEAR),
            );
        }
        Self(map)
    }
    pub(super) fn image(&self, name: &str, px: f32) -> Option<egui::Image<'static>> {
        self.0
            .get(name)
            .map(|t| egui::Image::from_texture((t.id(), vec2(px, px))))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A missing or unparsable icon would leave a blank bar button.
    #[test]
    fn every_icon_renders() {
        let ctx = egui::Context::default();
        let icons = Icons::load(&ctx);
        for (name, _) in ICONS {
            assert!(icons.image(name, 18.0).is_some(), "{name}");
        }
        // light strokes: a dark icon would vanish on the dark glass buttons
        for (name, svg) in ICONS {
            let tree = resvg::usvg::Tree::from_data(svg, &Default::default()).expect("svg");
            let mut pm = resvg::tiny_skia::Pixmap::new(24, 24).expect("pixmap");
            resvg::render(&tree, Default::default(), &mut pm.as_mut());
            let brightest = pm
                .pixels()
                .iter()
                .map(|p| p.demultiply())
                .filter(|c| c.alpha() > 200)
                .map(|c| c.red().min(c.green()).min(c.blue()))
                .max();
            assert!(brightest.is_some_and(|v| v > 180), "{name}: {brightest:?}");
        }
    }
}

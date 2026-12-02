//! Small pure pieces of the Python app, ported one to one:
//! `failover.py`, `launchbatch.py`, `clicks.py`, `state.py` and the helpers
//! from `measure.py` / `app.py` (`format_bytes`, `is_tall_or_wide`, `_fit_size`).

use std::collections::HashSet;
use std::ffi::OsStr;
use std::hash::Hash;

/// Next index after `index` (wrapping) that has not failed; `None` when the
/// list is empty or every file failed.
pub fn next_unfailed(index: i64, n: usize, failed: &HashSet<usize>) -> Option<usize> {
    if n == 0 {
        return None;
    }
    let start = if (0..n as i64).contains(&index) {
        index
    } else {
        -1
    };
    (1..=n as i64)
        .map(|step| (start + step).rem_euclid(n as i64) as usize)
        .find(|c| !failed.contains(c))
}

/// Numbers play attempts so each attempt's failure is handled exactly once.
#[derive(Default)]
pub struct AttemptGate {
    pub seq: u64,
    handled: Option<u64>,
}

impl AttemptGate {
    pub fn begin(&mut self) -> u64 {
        self.seq += 1;
        self.seq
    }
    /// True the first time the current attempt reports a failure.
    pub fn claim_failure(&mut self) -> bool {
        if self.handled == Some(self.seq) {
            return false;
        }
        self.handled = Some(self.seq);
        true
    }
    pub fn is_current(&self, seq: u64) -> bool {
        seq == self.seq
    }
}

/// Merges near-simultaneous "Open with" launches (one process per selected
/// file) into ONE playlist. Paths are kept as given (`PathBuf` in the app, so
/// names that are not valid Unicode survive).
pub struct LaunchBatcher<T = String> {
    window: f64,
    paths: Vec<T>,
    last: Option<f64>,
}

impl<T: Clone + Eq + Hash + AsRef<OsStr>> LaunchBatcher<T> {
    pub fn new(window_s: f64) -> Self {
        Self {
            window: window_s.max(0.1),
            paths: Vec::new(),
            last: None,
        }
    }
    fn clean(paths: &[T]) -> Vec<T> {
        paths
            .iter()
            .filter(|p| !p.as_ref().to_string_lossy().trim().is_empty())
            .cloned()
            .collect()
    }
    pub fn start(&mut self, paths: &[T], now: f64) {
        self.paths = Self::clean(paths);
        self.last = Some(now);
    }
    /// A forwarded launch: the list to open, or `None` when it carried no
    /// paths (it only asks to raise the window).
    pub fn add(&mut self, paths: &[T], now: f64) -> Option<Vec<T>> {
        let new = Self::clean(paths);
        if new.is_empty() {
            return None;
        }
        let mut merged = match self.last {
            Some(last) if now - last <= self.window => self.paths.clone(),
            _ => Vec::new(),
        };
        let mut seen: HashSet<T> = merged.iter().cloned().collect();
        for p in new {
            if seen.insert(p.clone()) {
                merged.push(p);
            }
        }
        self.paths = merged.clone();
        self.last = Some(now);
        Some(merged)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Click {
    Single,
    Double,
}

/// Turns polled (time, button down) samples into single / double clicks:
/// a single click is reported only once the double-click interval passed.
pub struct ClickDetector {
    interval: f64,
    was_down: bool,
    pending: bool,
    t_first: f64,
}

impl ClickDetector {
    pub fn new(interval_s: f64) -> Self {
        Self {
            interval: interval_s.max(0.1),
            was_down: false,
            pending: false,
            t_first: 0.0,
        }
    }
    pub fn reset(&mut self) {
        self.pending = false;
    }
    pub fn feed(&mut self, now: f64, down: bool, hovering: bool, active: bool) -> Option<Click> {
        let mut event = None;
        if self.pending && now - self.t_first > self.interval {
            self.pending = false;
            event = Some(Click::Single);
        }
        let pressed = down && !self.was_down;
        self.was_down = down;
        if pressed && hovering && active {
            if self.pending {
                self.pending = false;
                event = Some(Click::Double);
            } else {
                self.pending = true;
                self.t_first = now;
            }
        }
        event
    }
}

/// Which controls a file kind gets (`state.CONTROLS`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Controls {
    pub seek: bool,
    pub time: bool,
    pub volume: bool,
    pub speed: bool,
    pub looping: bool,
    pub play: bool,
    pub zoom: bool,
    pub fit: bool,
    pub rotate: bool,
    /// `None` where the Python dict has no "fill" key (image, animated).
    pub fill: Option<bool>,
}

/// Unknown kinds get the video set, like `controls_for_kind`.
pub fn controls_for_kind(kind: &str) -> Controls {
    let c = |seek, play, zoom, rotate, fill| Controls {
        seek,
        time: seek,
        volume: seek,
        speed: seek,
        looping: seek,
        play,
        zoom,
        fit: zoom,
        rotate,
        fill,
    };
    match kind {
        "image" => c(false, false, true, true, None),
        "animated" => c(false, true, true, false, None),
        "audio" => c(true, true, false, false, Some(false)),
        _ => c(true, true, false, false, Some(true)),
    }
}

/// "2.4 MB", "800 KB", "512 B" (negative sizes: "—").
pub fn format_bytes(n: i64) -> String {
    if n < 0 {
        return "—".into();
    }
    if n < 1024 {
        return format!("{n} B");
    }
    let mut size = n as f64 / 1024.0;
    for unit in ["KB", "MB"] {
        // compare the ROUNDED value: 1048575 B is "1.0 MB", not "1024.0 KB"
        if (size * 10.0).round() / 10.0 < 1024.0 {
            return format!("{size:.1} {unit}");
        }
        size /= 1024.0;
    }
    format!("{size:.1} GB")
}

/// The long-photo exception: taller than 1:2 or wider than 3:1.
pub fn is_tall_or_wide(w: i64, h: i64) -> bool {
    w > 0 && h > 0 && (h as f64 / w as f64 > 2.0 || w as f64 / h as f64 > 3.0)
}

/// Window size for media: native size, at most 90% of the available screen,
/// at least 360 px wide when the screen allows (`_fit_size`).
pub fn fit_size(w: i64, h: i64, aw: f64, ah: f64) -> (i64, i64) {
    if w <= 0 || h <= 0 {
        return (800, 600);
    }
    let (wf, hf) = (w as f64, h as f64);
    let mut scale = 1.0f64.min(0.90 * aw / wf).min(0.90 * ah / hf);
    if wf * scale < 360.0 {
        scale = (360.0 / wf).min(0.90 * aw / wf).min(0.90 * ah / hf);
    }
    (((wf * scale) as i64).max(60), ((hf * scale) as i64).max(60))
}

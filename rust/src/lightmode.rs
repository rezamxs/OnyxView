//! Automatic light mode: when this PC drops too many video frames, the video
//! is reopened with cheaper decoding and smaller frames for the session.

use std::collections::VecDeque;

/// Settings → light mode.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum LightPref {
    #[default]
    Auto,
    Always,
    Off,
}

pub const WARMUP_S: f64 = 2.0;
pub const WINDOW_S: f64 = 5.0;
pub const MIN_DROPPED: i64 = 12;
pub const MIN_SHARE: f64 = 0.20;
/// Longest frame side in light mode.
pub const LIGHT_MAX_SIDE: u32 = 1280;

/// Watches libVLC's displayed/lost picture counters of one playback.
#[derive(Default)]
pub struct DropWatch {
    start: Option<f64>,
    /// (time, displayed, lost) samples inside the window
    samples: VecDeque<(f64, i64, i64)>,
}

impl DropWatch {
    /// A new file (or a reopen) started.
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// Feed the cumulative counters; true = switch to light mode.
    pub fn feed(&mut self, now: f64, displayed: i64, lost: i64) -> bool {
        let start = *self.start.get_or_insert(now);
        if now - start < WARMUP_S {
            return false;
        }
        self.samples.push_back((now, displayed, lost));
        while self.samples.front().is_some_and(|s| now - s.0 > WINDOW_S) {
            self.samples.pop_front();
        }
        let (Some(a), Some(b)) = (self.samples.front(), self.samples.back()) else {
            return false;
        };
        let dropped = b.2 - a.2;
        let total = dropped + (b.1 - a.1);
        dropped >= MIN_DROPPED && total > 0 && dropped as f64 >= MIN_SHARE * total as f64
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 25 fps for `secs` seconds, `lost_per_s` of them dropped, sampled 4x/s.
    fn run(w: &mut DropWatch, from: f64, secs: f64, lost_per_s: f64) -> Option<f64> {
        let mut t = from;
        while t < from + secs {
            let lost = (t * lost_per_s) as i64;
            let shown = (t * 25.0) as i64 - lost;
            if w.feed(t, shown, lost) {
                return Some(t);
            }
            t += 0.25;
        }
        None
    }

    #[test]
    fn smooth_playback_stays_normal() {
        let mut w = DropWatch::default();
        assert_eq!(run(&mut w, 0.0, 30.0, 1.0), None); // 4% dropped
    }

    #[test]
    fn heavy_drops_switch_after_warmup() {
        let mut w = DropWatch::default();
        let at = run(&mut w, 0.0, 30.0, 10.0).expect("40% dropped");
        assert!(at >= WARMUP_S, "{at}");
    }

    #[test]
    fn warmup_drops_are_ignored() {
        let mut w = DropWatch::default();
        // 50 frames lost while starting, then clean
        assert!(!w.feed(0.0, 0, 0));
        assert!(!w.feed(1.9, 0, 50));
        let mut t = 2.0;
        while t < 20.0 {
            assert!(!w.feed(t, (t * 25.0) as i64, 50), "{t}");
            t += 0.25;
        }
    }

    #[test]
    fn needs_both_count_and_share() {
        let mut w = DropWatch::default();
        // few frames (slideshow-like 2 fps) all dropped: share high, count low
        let mut t = 0.0;
        while t < 20.0 {
            assert!(!w.feed(t, 0, (t * 2.0) as i64 / 2), "{t}");
            t += 0.5;
        }
    }
}

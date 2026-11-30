//! Where the user left each video/audio file, to resume there next time.

use serde::{Deserialize, Serialize};

pub const MAX_ENTRIES: usize = 500;

/// Worth remembering: not a short file, not just started, not nearly done.
pub fn worth_saving(pos_ms: i64, len_ms: i64) -> bool {
    len_ms >= 60_000 && pos_ms >= 10_000 && pos_ms < len_ms - 20_000 && pos_ms < len_ms * 95 / 100
}

/// path -> position in ms, oldest first (the newest is last).
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ResumeBook {
    entries: Vec<(String, i64)>,
}

impl ResumeBook {
    pub fn get(&self, path: &str) -> Option<i64> {
        self.entries.iter().find(|(p, _)| p == path).map(|e| e.1)
    }

    /// Remember `pos_ms` (or forget the file when it is not worth saving).
    pub fn record(&mut self, path: &str, pos_ms: i64, len_ms: i64) {
        self.forget(path);
        if worth_saving(pos_ms, len_ms) {
            self.entries.push((path.to_string(), pos_ms));
            let extra = self.entries.len().saturating_sub(MAX_ENTRIES);
            self.entries.drain(..extra);
        }
    }

    /// Played to the end, or the user started it over.
    pub fn forget(&mut self, path: &str) {
        self.entries.retain(|(p, _)| p != path);
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rules() {
        assert!(worth_saving(30_000, 600_000));
        assert!(!worth_saving(30_000, 59_999), "short file");
        assert!(!worth_saving(9_999, 600_000), "just started");
        assert!(!worth_saving(581_000, 600_000), "last 20 s");
        assert!(!worth_saving(5_700_000, 6_000_000), "last 5%");
        assert!(worth_saving(5_600_000, 6_000_000));
    }

    #[test]
    fn records_forgets_and_caps() {
        let mut b = ResumeBook::default();
        b.record("a", 30_000, 600_000);
        assert_eq!(b.get("a"), Some(30_000));
        b.record("a", 590_000, 600_000); // near the end -> forgotten
        assert_eq!(b.get("a"), None);
        for i in 0..MAX_ENTRIES + 10 {
            b.record(&i.to_string(), 30_000, 600_000);
        }
        assert_eq!(b.len(), MAX_ENTRIES);
        assert_eq!(b.get("0"), None, "oldest dropped");
        b.record("10", 40_000, 600_000); // refreshed -> newest
        b.record("new", 30_000, 600_000);
        assert_eq!(b.get("10"), Some(40_000));
        assert_eq!(b.get("11"), None);
        b.forget("new");
        assert_eq!(b.get("new"), None);
    }
}

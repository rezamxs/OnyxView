//! Thumbnail bookkeeping for the sidebar, ported from `onyxview/thumbindex.py`:
//! path -> row map, an LRU cache of finished icons, queued / failed sets so a
//! file is decoded at most once, and finished icons handed out in batches.

use std::collections::{HashMap, HashSet};
use std::num::NonZeroUsize;

use lru::LruCache;

pub struct ThumbBook<T: Clone> {
    pub cache: LruCache<String, T>,
    pub row_of: HashMap<String, usize>,
    pub queued: HashSet<String>,
    pub failed: HashSet<String>,
    /// insertion-ordered like Python's OrderedDict (re-insert keeps the slot)
    pending: Vec<(String, T)>,
}

impl<T: Clone> ThumbBook<T> {
    pub fn new(cache_max: usize) -> Self {
        Self {
            cache: LruCache::new(NonZeroUsize::new(cache_max.max(1)).unwrap_or(NonZeroUsize::MIN)),
            row_of: HashMap::new(),
            queued: HashSet::new(),
            failed: HashSet::new(),
            pending: Vec::new(),
        }
    }

    /// The list is being rebuilt: old rows are gone.
    pub fn reset_rows(&mut self) {
        self.row_of.clear();
        self.pending.clear();
    }

    pub fn add_row(&mut self, path: &str, row: usize) {
        self.row_of.insert(path.to_string(), row);
    }

    pub fn get(&mut self, path: &str) -> Option<T> {
        self.cache.get(path).cloned()
    }

    /// The paths (in order) that still need a decode, marked queued.
    pub fn to_queue<'a>(&mut self, paths: impl IntoIterator<Item = &'a str>) -> Vec<String> {
        let mut out = Vec::new();
        for p in paths {
            if self.cache.contains(p) || self.queued.contains(p) || self.failed.contains(p) {
                continue;
            }
            self.queued.insert(p.to_string());
            out.push(p.to_string());
        }
        out
    }

    /// Stale off-screen work was dropped: those paths may be queued again.
    pub fn forget_queued(&mut self) {
        self.queued.clear();
    }

    pub fn loaded(&mut self, path: &str, icon: T) {
        self.queued.remove(path);
        self.cache.put(path.to_string(), icon.clone());
        if self.row_of.contains_key(path) {
            match self.pending.iter_mut().find(|(p, _)| p == path) {
                Some(slot) => slot.1 = icon,
                None => self.pending.push((path.to_string(), icon)),
            }
        }
    }

    pub fn load_failed(&mut self, path: &str) {
        self.queued.remove(path);
        self.failed.insert(path.to_string());
    }

    /// (row, path, icon) for every icon finished since the last call.
    pub fn take_pending(&mut self) -> Vec<(usize, String, T)> {
        let out = self
            .pending
            .iter()
            .filter_map(|(p, icon)| {
                self.row_of
                    .get(p)
                    .map(|&row| (row, p.clone(), icon.clone()))
            })
            .collect();
        self.pending.clear();
        out
    }
}

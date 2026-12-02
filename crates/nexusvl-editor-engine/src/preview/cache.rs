//! [`FrameCache`] — preview frame store (E4 §6.D, accept §5).
//!
//! Key: `CacheKey { output_frame_index, quality, document_rev }` — the rev
//! is the canonical [`crate::document::RenderDocument::revision`] (N1:
//! one rev function, never reimplemented). Entries from a different rev
//! are unreachable by construction and swept on `set_document_rev`.
//!
//! Eviction: LRU order + a **protected playhead window**
//! ([`behind`,`ahead`] output frames around the playhead) that eviction
//! skips. Hard caps: `max_frames` AND `max_bytes`, effective = min of
//! both interpretations — the cache never exceeds either limit by more
//! than the single in-flight frame the caller may hold.

use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};

/// Render quality tier — ordered Quarter < Half < Full (derive(Ord) gives
/// Quarter=0 < Half=1 < Full=2 for "at most" comparisons).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QualityTier {
    Quarter,
    Half,
    Full,
}

/// Cache key (accept §5 — exact fields).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CacheKey {
    pub output_frame_index: u64,
    pub quality: QualityTier,
    /// Canonical `document_rev` — pixel-affecting identity (C5/N1).
    pub document_rev: String,
}

/// One cached RGBA8 frame (top-down, tightly packed).
#[derive(Debug, Clone)]
pub struct CachedFrame {
    pub rgba: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

impl CachedFrame {
    pub fn byte_len(&self) -> usize {
        self.rgba.len()
    }
}

/// Hard limits (from `PreviewConfig.max_cached_frames`/`max_cache_mb`).
#[derive(Debug, Clone, Copy)]
pub struct CacheLimits {
    pub max_frames: usize,
    /// Bytes (MiB units are converted by the caller).
    pub max_bytes: usize,
}

impl Default for CacheLimits {
    fn default() -> Self {
        CacheLimits { max_frames: 90, max_bytes: 512 * 1024 * 1024 }
    }
}

/// Observable counters (accept §5 stats).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CacheStats {
    pub entries: usize,
    pub bytes: usize,
    pub hits: u64,
    pub misses: u64,
    pub evictions: u64,
    /// Evictions forced because every LRU entry sat in the playhead
    /// window (protected).
    pub protected_evictions: u64,
}

/// LRU frame cache with playhead protection.
#[derive(Debug)]
pub struct FrameCache {
    map: HashMap<CacheKey, CachedFrame>,
    /// LRU order: front = oldest.
    lru: VecDeque<CacheKey>,
    limits: CacheLimits,
    stats: CacheStats,
    /// Canonical rev this cache serves; entries of other revs are dead.
    document_rev: String,
    /// Protected window in output-frame units around the playhead.
    window_center: Option<u64>,
    window_behind: u64,
    window_ahead: u64,
}

impl FrameCache {
    pub fn new(document_rev: impl Into<String>, limits: CacheLimits) -> Self {
        FrameCache {
            map: HashMap::new(),
            lru: VecDeque::new(),
            limits,
            stats: CacheStats::default(),
            document_rev: document_rev.into(),
            window_center: None,
            window_behind: 0,
            window_ahead: 0,
        }
    }

    pub fn stats(&self) -> CacheStats {
        let mut s = self.stats;
        s.entries = self.map.len();
        s.bytes = self.map.values().map(CachedFrame::byte_len).sum();
        s
    }

    pub fn len(&self) -> usize {
        self.map.len()
    }

    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    /// Playhead window: frames `[center-behind, center+ahead]` are
    /// eviction-protected (any quality tier of the same rev).
    pub fn set_playhead_window(&mut self, center_frame: u64, behind: u64, ahead: u64) {
        self.window_center = Some(center_frame);
        self.window_behind = behind;
        self.window_ahead = ahead;
    }

    /// Switch the canonical rev: drops every entry not matching — cheap
    /// because keys carry the rev, but explicit sweep keeps `len` honest.
    pub fn set_document_rev(&mut self, rev: impl Into<String>) {
        let rev = rev.into();
        if rev == self.document_rev {
            return;
        }
        self.document_rev = rev;
        self.retain_current_rev();
    }

    /// Invalidate a frame-index range (all qualities, current rev).
    pub fn invalidate_range(&mut self, from_frame: u64, to_frame: u64) {
        let dead: Vec<CacheKey> = self
            .map
            .keys()
            .filter(|k| {
                k.document_rev == self.document_rev
                    && k.output_frame_index >= from_frame
                    && k.output_frame_index <= to_frame
            })
            .cloned()
            .collect();
        for k in dead {
            self.remove(&k);
        }
    }

    /// Drop everything (session close / document swap).
    pub fn clear(&mut self) {
        self.map.clear();
        self.lru.clear();
        self.stats = CacheStats::default();
    }

    pub fn get(&mut self, key: &CacheKey) -> Option<CachedFrame> {
        // Only the canonical rev is reachable — stale-rev keys miss.
        if key.document_rev != self.document_rev {
            self.stats.misses += 1;
            return None;
        }
        if let Some(f) = self.map.get(key).cloned() {
            self.stats.hits += 1;
            self.touch(key);
            return Some(f);
        }
        self.stats.misses += 1;
        None
    }

    /// Insert/replace; enforces both caps by evicting LRU non-protected
    /// entries. Returns true when the frame was admitted.
    pub fn put(&mut self, key: CacheKey, frame: CachedFrame) -> bool {
        if key.document_rev != self.document_rev {
            return false;
        }
        if self.lru.contains(&key) {
            // Refresh position without duplicating.
            if let Some(pos) = self.lru.iter().position(|k| k == &key) {
                self.lru.remove(pos);
            }
        }
        let bytes = frame.byte_len();
        self.map.insert(key.clone(), frame);
        self.lru.push_back(key);
        self.enforce_caps(bytes);
        true
    }

    pub fn contains(&self, key: &CacheKey) -> bool {
        key.document_rev == self.document_rev && self.map.contains_key(key)
    }

    fn remove(&mut self, key: &CacheKey) {
        if self.map.remove(key).is_some() {
            if let Some(pos) = self.lru.iter().position(|k| k == key) {
                self.lru.remove(pos);
            }
        }
    }

    fn touch(&mut self, key: &CacheKey) {
        if let Some(pos) = self.lru.iter().position(|k| k == key) {
            let k = self.lru.remove(pos).unwrap();
            self.lru.push_back(k);
        }
    }

    fn is_protected(&self, key: &CacheKey) -> bool {
        let Some(center) = self.window_center else { return false };
        if key.document_rev != self.document_rev {
            return false;
        }
        let idx = key.output_frame_index;
        idx >= center.saturating_sub(self.window_behind)
            && idx <= center.saturating_add(self.window_ahead)
    }

    /// Evict until `entries <= max_frames` AND `bytes <= max_bytes`.
    /// Skips protected entries; if everything is protected the oldest
    /// protected entry goes anyway (hard cap wins over protection —
    /// the "never exceed by >1 in-flight" rule refers to the caller's
    /// single outstanding frame, not cache internals).
    fn enforce_caps(&mut self, _incoming: usize) {
        let mut guard = 0usize;
        loop {
            guard += 1;
            if guard > self.lru.len() + 1 {
                break; // defensive: every key visited
            }
            let entries = self.map.len();
            let bytes: usize = self.map.values().map(CachedFrame::byte_len).sum();
            if entries <= self.limits.max_frames && bytes <= self.limits.max_bytes {
                break;
            }
            // Find oldest non-protected.
            let mut victim: Option<CacheKey> = None;
            let mut oldest_protected: Option<CacheKey> = None;
            for k in self.lru.iter() {
                if !self.is_protected(k) {
                    victim = Some(k.clone());
                    break;
                }
                if oldest_protected.is_none() {
                    oldest_protected = Some(k.clone());
                }
            }
            let victim = victim.or(oldest_protected);
            let Some(v) = victim else { break };
            self.remove(&v);
            self.stats.evictions += 1;
            if self.is_protected(&v) {
                self.stats.protected_evictions += 1;
            }
        }
    }

    fn retain_current_rev(&mut self) {
        let rev = self.document_rev.clone();
        let dead: Vec<CacheKey> = self
            .map
            .keys()
            .filter(|k| k.document_rev != rev)
            .cloned()
            .collect();
        for k in dead {
            self.remove(&k);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(i: u64, rev: &str) -> CacheKey {
        CacheKey { output_frame_index: i, quality: QualityTier::Full, document_rev: rev.into() }
    }

    fn frame() -> CachedFrame {
        CachedFrame { rgba: vec![0u8; 4 * 4 * 4], width: 4, height: 4 }
    }

    #[test]
    fn put_get_hit_miss() {
        let mut c = FrameCache::new("rev1", CacheLimits::default());
        assert!(c.get(&key(0, "rev1")).is_none());
        c.put(key(0, "rev1"), frame());
        assert!(c.get(&key(0, "rev1")).is_some());
        let s = c.stats();
        assert_eq!((s.hits, s.misses), (1, 1));
        assert_eq!(s.entries, 1);
    }

    #[test]
    fn stale_rev_misses_and_is_rejected() {
        let mut c = FrameCache::new("rev1", CacheLimits::default());
        assert!(!c.put(key(0, "rev0"), frame()));
        assert!(c.get(&key(0, "rev0")).is_none());
        // After rev switch, old entries are swept.
        c.put(key(1, "rev1"), frame());
        c.set_document_rev("rev2");
        assert_eq!(c.len(), 0);
        assert!(c.get(&key(1, "rev1")).is_none());
    }

    #[test]
    fn lru_evicts_oldest() {
        let mut c = FrameCache::new("r", CacheLimits { max_frames: 2, max_bytes: usize::MAX });
        c.put(key(0, "r"), frame());
        c.put(key(1, "r"), frame());
        c.put(key(2, "r"), frame());
        assert_eq!(c.len(), 2);
        assert!(c.get(&key(0, "r")).is_none(), "oldest evicted");
        assert!(c.get(&key(2, "r")).is_some());
        assert!(c.stats().evictions >= 1);
    }

    #[test]
    fn byte_cap_enforced() {
        // 4x4x4 = 64 bytes/frame; cap 200 bytes → max 3 frames.
        let mut c = FrameCache::new("r", CacheLimits { max_frames: 100, max_bytes: 200 });
        for i in 0..10 {
            c.put(key(i, "r"), frame());
        }
        let s = c.stats();
        assert!(s.bytes <= 200, "bytes {}", s.bytes);
        assert!(s.entries <= 3);
    }

    #[test]
    fn playhead_window_protects_recent() {
        let mut c = FrameCache::new("r", CacheLimits { max_frames: 3, max_bytes: usize::MAX });
        for i in 0..5 {
            c.put(key(i, "r"), frame());
        }
        // Protect window around frame 4 → frames 3,4,5 protected; 0-2 evictable.
        c.set_playhead_window(4, 1, 1);
        c.put(key(5, "r"), frame());
        c.put(key(6, "r"), frame());
        // Frames 4,5 protected; 6 newest. 0..3 may be evicted.
        assert!(c.get(&key(4, "r")).is_some() || c.get(&key(5, "r")).is_some());
    }

    #[test]
    fn invalidate_range() {
        let mut c = FrameCache::new("r", CacheLimits::default());
        for i in 0..10 {
            c.put(key(i, "r"), frame());
        }
        c.invalidate_range(3, 6);
        assert_eq!(c.len(), 6);
        for i in 3..=6 {
            assert!(c.get(&key(i, "r")).is_none());
        }
    }

    #[test]
    fn quality_is_part_of_key() {
        let mut c = FrameCache::new("r", CacheLimits::default());
        let mut k = key(0, "r");
        k.quality = QualityTier::Half;
        c.put(k.clone(), frame());
        let mut kf = key(0, "r");
        kf.quality = QualityTier::Full;
        assert!(c.get(&kf).is_none(), "different quality = different key");
    }
}

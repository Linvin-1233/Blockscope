//! Host-side LRU cache of encoded page records for the residency session.
//!
//! When the arenas evict a page its records would be dropped, and a camera
//! that returns to the page would mesh and encode it again. This cache
//! keeps the records in host memory under a byte budget so the revisit
//! uploads instead. The host has an order of magnitude more memory than
//! the card's working set; a few gigabytes of records cover every page a
//! camera can reach.
//!
//! The cache is keyed by page origin alone. The records depend only on
//! the lighting profile and the frame origin, both fixed when the session
//! opens; the session refuses a frame whose lighting differs, which is
//! what makes the key valid.
//!
//! Pure CPU logic. No device, no `wgpu`; unit tested without a GPU.

use super::residency_encode::PageRecords;
use std::collections::BTreeMap;
use std::sync::Arc;

/// Fraction of host RAM the cache may hold.
const HOST_CACHE_PERCENT: u64 = 10;
/// Floor and ceiling so a tiny host still caches something and a huge
/// one does not hand the session more records than any camera can reach.
pub(super) const MIN_HOST_CACHE_BYTES: u64 = 64 * 1024 * 1024;
pub(super) const MAX_HOST_CACHE_BYTES: u64 = 8 * 1024 * 1024 * 1024;
/// RAM assumed when the caller does not say: a mid-range desktop. Ten
/// percent is 800 MB, enough for every page of a typical build.
const ASSUMED_RAM_BYTES: u64 = 8 * 1024 * 1024 * 1024;

/// The cache budget for a host with `total_ram_bytes` of physical memory.
/// Ten percent, clamped to the floor and ceiling. The caller detects the
/// RAM; this crate does not probe platforms.
pub fn host_cache_budget(total_ram_bytes: u64) -> u64 {
    (total_ram_bytes.saturating_mul(HOST_CACHE_PERCENT) / 100)
        .clamp(MIN_HOST_CACHE_BYTES, MAX_HOST_CACHE_BYTES)
}

/// The default budget when the caller does not pass one.
pub(super) fn default_host_cache_budget() -> u64 {
    host_cache_budget(ASSUMED_RAM_BYTES)
}

/// LRU cache of page records under a byte budget.
///
/// Each entry carries the stamp of its insertion; when the budget is
/// full the lowest stamp leaves. A page that is taken out and later
/// re-inserted gets a new stamp, which is what makes it LRU: the page
/// the camera has most recently left is the last to go.
pub(super) struct HostCache {
    entries: BTreeMap<[i32; 3], (u64, Arc<PageRecords>)>,
    max_bytes: u64,
    bytes: u64,
    next_stamp: u64,
    hits: u64,
    misses: u64,
    evictions: u64,
}

impl HostCache {
    pub(super) fn new(max_bytes: u64) -> Self {
        Self {
            entries: BTreeMap::new(),
            max_bytes,
            bytes: 0,
            next_stamp: 0,
            hits: 0,
            misses: 0,
            evictions: 0,
        }
    }

    /// Change the budget. Entries leave, lowest stamp first, until the
    /// cache fits. Zero disables the cache.
    pub(super) fn set_max_bytes(&mut self, max_bytes: u64) {
        self.max_bytes = max_bytes;
        while self.bytes > self.max_bytes {
            if !self.evict_lowest() {
                break;
            }
        }
    }

    pub(super) fn max_bytes(&self) -> u64 {
        self.max_bytes
    }

    pub(super) fn bytes(&self) -> u64 {
        self.bytes
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub(super) fn len(&self) -> usize {
        self.entries.len()
    }

    pub(super) fn hits(&self) -> u64 {
        self.hits
    }

    pub(super) fn misses(&self) -> u64 {
        self.misses
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub(super) fn evictions(&self) -> u64 {
        self.evictions
    }

    /// Take a page's records out, counting a hit or a miss. A hit is
    /// always followed by an upload, so the entry leaves; the caller
    /// holds the only `Arc` once the page is resident again.
    pub(super) fn take(&mut self, origin: [i32; 3]) -> Option<Arc<PageRecords>> {
        match self.entries.remove(&origin) {
            Some((_, records)) => {
                self.bytes = self.bytes.saturating_sub(records.record_bytes());
                self.hits += 1;
                Some(records)
            }
            None => {
                self.misses += 1;
                None
            }
        }
    }

    /// Put a page's records in. An entry too large for the whole budget
    /// is refused rather than stored over budget. Replaces an entry for
    /// the same origin.
    pub(super) fn insert(&mut self, origin: [i32; 3], records: Arc<PageRecords>) {
        let page_bytes = records.record_bytes();
        if page_bytes > self.max_bytes {
            return;
        }
        if let Some((_, old)) = self.entries.remove(&origin) {
            self.bytes = self.bytes.saturating_sub(old.record_bytes());
        }
        while self.bytes.saturating_add(page_bytes) > self.max_bytes {
            if !self.evict_lowest() {
                break;
            }
        }
        let stamp = self.next_stamp;
        self.next_stamp = self.next_stamp.wrapping_add(1);
        self.entries.insert(origin, (stamp, records));
        self.bytes += page_bytes;
    }

    /// Remove the entry with the lowest stamp. Returns whether anything
    /// was removed.
    fn evict_lowest(&mut self) -> bool {
        let Some((&origin, _)) = self.entries.iter().min_by_key(|(_, (stamp, _))| *stamp) else {
            return false;
        };
        if let Some((_, records)) = self.entries.remove(&origin) {
            self.bytes = self.bytes.saturating_sub(records.record_bytes());
            self.evictions += 1;
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::{
        HostCache, MAX_HOST_CACHE_BYTES, MIN_HOST_CACHE_BYTES, default_host_cache_budget,
        host_cache_budget,
    };
    use crate::RenderOptions;
    use blockscope_mesh::{ColorBlockCatalog, MeshLimits, PageMesher};
    use blockscope_scene::{BlockStateKey, PackedIndices, Region, Scene, SceneMetadata};
    use std::sync::Arc;

    use super::super::residency_encode::{PageRecords, SLOT_QUADS, encode_page};

    const MB: u64 = 1024 * 1024;

    /// One stone block at `origin`, alone in its page. The page origin is
    /// the block's 16-aligned cell.
    fn records_at(origin: [i32; 3]) -> Arc<PageRecords> {
        let region = Region {
            name: "page".to_string(),
            origin: origin.map(i64::from),
            size: [1, 1, 1],
            data_version: 3700,
            palette: vec![
                BlockStateKey::simple("minecraft:air"),
                BlockStateKey::simple("minecraft:stone"),
            ],
            states: PackedIndices::from_values(1, &[1]).unwrap(),
            block_entities: Vec::new(),
            entities: Vec::new(),
            pending_block_tick_count: 0,
            pending_fluid_tick_count: 0,
        };
        let scene = Scene::new(
            SceneMetadata {
                litematic_version: 7,
                minecraft_data_version: 3700,
                ..Default::default()
            },
            vec![region],
            Vec::new(),
        )
        .unwrap();
        let catalog = ColorBlockCatalog::default();
        let mut mesher =
            PageMesher::new(&scene, &catalog, &MeshLimits::default(), Default::default()).unwrap();
        let page = mesher.build_page(origin).unwrap();
        Arc::new(encode_page(
            &page,
            &RenderOptions::default(),
            [0, 0, 0],
            SLOT_QUADS,
        ))
    }

    #[test]
    fn budget_is_ten_percent_of_ram_within_bounds() {
        let gib = 1024 * MB;
        assert_eq!(host_cache_budget(48 * gib), 48 * gib / 10);
        assert_eq!(host_cache_budget(8 * gib), 8 * gib / 10);
        // 4 GB hosts are above the floor: ten percent is 410 MiB.
        assert_eq!(host_cache_budget(4 * gib), 4 * gib / 10);
        assert!(host_cache_budget(4 * gib) > MIN_HOST_CACHE_BYTES);
        // 256 MB hosts land on the floor.
        assert_eq!(host_cache_budget(256 * MB), MIN_HOST_CACHE_BYTES);
        // 128 GB hosts land on the ceiling.
        assert_eq!(host_cache_budget(128 * gib), MAX_HOST_CACHE_BYTES);
        assert_eq!(default_host_cache_budget(), host_cache_budget(8 * gib));
    }

    #[test]
    fn take_returns_what_insert_stored_and_removes_it() {
        let mut cache = HostCache::new(1024 * MB);
        let records = records_at([0, 0, 0]);
        let bytes = records.record_bytes();
        assert!(bytes > 0);
        cache.insert([0, 0, 0], records.clone());
        assert_eq!(cache.bytes(), bytes);
        assert_eq!(cache.len(), 1);
        let taken = cache.take([0, 0, 0]).unwrap();
        assert!(Arc::ptr_eq(&taken, &records), "the same Arc, no clone");
        assert_eq!(cache.bytes(), 0);
        assert!(cache.len() == 0);
        assert_eq!(cache.hits(), 1);
        assert_eq!(cache.misses(), 0);
    }

    #[test]
    fn take_of_an_absent_page_counts_a_miss() {
        let mut cache = HostCache::new(1024 * MB);
        assert!(cache.take([0, 0, 0]).is_none());
        assert_eq!(cache.misses(), 1);
        assert_eq!(cache.hits(), 0);
    }

    #[test]
    fn a_full_budget_evicts_the_lowest_stamp() {
        // Three pages in a budget that holds two.
        let one = records_at([0, 0, 0]).record_bytes();
        let mut cache = HostCache::new(one * 2);
        cache.insert([0, 0, 0], records_at([0, 0, 0]));
        cache.insert([16, 0, 0], records_at([16, 0, 0]));
        // Touch the first so it is the most recently inserted.
        let first = cache.take([0, 0, 0]).unwrap();
        cache.insert([0, 0, 0], first);
        // The third insert must evict the second page, the lowest stamp.
        cache.insert([32, 0, 0], records_at([32, 0, 0]));
        assert!(
            cache.entries.contains_key(&[0, 0, 0]),
            "recently touched stays"
        );
        assert!(!cache.entries.contains_key(&[16, 0, 0]), "oldest leaves");
        assert!(cache.entries.contains_key(&[32, 0, 0]));
        assert_eq!(cache.evictions(), 1);
        assert_eq!(cache.bytes(), one * 2);
    }

    #[test]
    fn insert_replaces_the_same_origin_and_charges_once() {
        let mut cache = HostCache::new(1024 * MB);
        let a = records_at([0, 0, 0]);
        let b = records_at([0, 0, 0]);
        cache.insert([0, 0, 0], a);
        cache.insert([0, 0, 0], b.clone());
        assert_eq!(cache.len(), 1);
        assert_eq!(cache.bytes(), b.record_bytes());
    }

    #[test]
    fn an_entry_larger_than_the_whole_budget_is_refused() {
        let one = records_at([0, 0, 0]).record_bytes();
        let mut cache = HostCache::new(one / 2);
        cache.insert([0, 0, 0], records_at([0, 0, 0]));
        assert_eq!(cache.len(), 0, "never stored over budget");
        assert_eq!(cache.bytes(), 0);
    }

    #[test]
    fn zero_bytes_disables_the_cache() {
        let mut cache = HostCache::new(0);
        cache.insert([0, 0, 0], records_at([0, 0, 0]));
        assert_eq!(cache.len(), 0);
        assert!(cache.take([0, 0, 0]).is_none());
    }

    #[test]
    fn shrinking_the_budget_evicts_until_it_fits() {
        let one = records_at([0, 0, 0]).record_bytes();
        let mut cache = HostCache::new(one * 4);
        for index in 0..4 {
            cache.insert([16 * index, 0, 0], records_at([16 * index, 0, 0]));
        }
        assert_eq!(cache.len(), 4);
        cache.set_max_bytes(one * 2);
        assert_eq!(cache.len(), 2);
        assert!(cache.bytes() <= one * 2);
        // The two that stayed are the most recently inserted.
        assert!(cache.entries.contains_key(&[48, 0, 0]));
        assert!(cache.entries.contains_key(&[32, 0, 0]));
    }

    #[test]
    fn bytes_count_records_not_class_sizes() {
        let records = records_at([0, 0, 0]);
        // One stone block alone: six quads, every one on the grid, so all
        // compact at 32 B and none in the fallback.
        assert_eq!(records.opaque.compact.len(), 6);
        assert!(records.opaque.fallback.is_empty());
        assert_eq!(records.record_bytes(), 6 * 32);
        let mut cache = HostCache::new(1024 * MB);
        cache.insert([0, 0, 0], records);
        assert_eq!(cache.bytes(), 6 * 32);
    }
}

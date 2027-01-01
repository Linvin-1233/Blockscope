use crate::{MeshError, MeshLimits};
use blockscope_scene::{BlockStateKey, Region, Scene};
use std::collections::{BTreeMap, BTreeSet};

/// A resolved world position.
#[derive(Debug, Clone, Copy)]
pub struct ResolvedBlockRef<'a> {
    pub region_index: usize,
    pub state: &'a BlockStateKey,
}

/// Resolves world positions across overlapping regions with a page index.
#[derive(Debug)]
pub struct SceneBlockView<'a> {
    scene: &'a Scene,
    page_index: BTreeMap<[i32; 3], Vec<usize>>,
    grid: Option<PageOwners>,
}

// When regions occupy disjoint pages, one region ID per page also supplies
// all halo queries. No per-page allocations or scans of the region list.
#[derive(Debug)]
struct PageOwners {
    min: [i32; 3],
    size: [usize; 3],
    owners: Vec<usize>,
    count: usize,
}

impl PageOwners {
    fn index(&self, page: [i32; 3]) -> Option<usize> {
        let local = |i: usize| page[i].wrapping_sub(self.min[i]) as usize;
        let [x, y, z] = [0, 1, 2].map(local);
        let [width, height, depth] = self.size;
        if x >= width || y >= height || z >= depth {
            return None;
        }
        Some((x * height + y) * depth + z)
    }

    fn keys(&self) -> impl Iterator<Item = [i32; 3]> + '_ {
        let [_, h, d] = self.size;
        self.owners
            .iter()
            .enumerate()
            .filter_map(move |(i, &owner)| {
                if owner == usize::MAX {
                    return None;
                }
                let local = [i / d / h, i / d % h, i % d];
                Some(std::array::from_fn(|a| self.min[a] + local[a] as i32))
            })
    }

    fn build(
        scene: &Scene,
        bounds: &[([i32; 3], [i32; 3])],
        limit: usize,
    ) -> Result<Option<Self>, MeshError> {
        let min = std::array::from_fn(|a| bounds.iter().map(|(low, _)| low[a]).min().unwrap());
        let size: [usize; 3] = std::array::from_fn(|a| {
            let last = bounds.iter().map(|(_, high)| high[a]).max().unwrap();
            (i64::from(last) - i64::from(min[a]) + 1) as usize
        });
        let Some(len) = size.into_iter().try_fold(1usize, usize::checked_mul) else {
            return Ok(None);
        };
        if !(262_144..=134_217_728).contains(&len)
            || len > limit
            || scene.statistics.non_air / 256 < len as u64
        {
            return Ok(None);
        }
        let mut grid = Self {
            min,
            size,
            owners: vec![usize::MAX; len],
            count: 0,
        };
        // Include air-only overlaps: later air must still erase earlier cells.
        for (id, &(low, high)) in bounds.iter().enumerate() {
            for x in low[0]..=high[0] {
                for y in low[1]..=high[1] {
                    for z in low[2]..=high[2] {
                        let Some(i) = grid.index([x, y, z]) else {
                            return Ok(None);
                        };
                        if grid.owners[i] != usize::MAX {
                            return Ok(None);
                        }
                        grid.owners[i] = id;
                    }
                }
            }
        }
        if scene.statistics.air == 0 {
            grid.count = grid.owners.iter().filter(|&&r| r != usize::MAX).count();
        } else {
            grid.owners.fill(usize::MAX);
            for (id, region) in scene.regions.iter().enumerate() {
                visit_region_pages(region, bounds[id], limit, |page| {
                    let i = grid.index(page).expect("page inside checked bounds");
                    grid.owners[i] = id;
                    grid.count += 1;
                    Ok(())
                })?;
            }
        }
        Ok(Some(grid))
    }
}

impl<'a> SceneBlockView<'a> {
    pub fn new(scene: &'a Scene, limits: &MeshLimits) -> Result<Self, MeshError> {
        let region_pages = scene
            .regions
            .iter()
            .map(region_page_bounds)
            .collect::<Result<Vec<_>, _>>()?;

        if scene.regions.len() > 1
            && let Some(grid) = PageOwners::build(scene, &region_pages, limits.max_pages)?
        {
            return Ok(Self {
                scene,
                page_index: BTreeMap::new(),
                grid: Some(grid),
            });
        }
        if scene.statistics.air == 0 {
            return Ok(Self {
                scene,
                grid: None,
                page_index: bbox_page_index(&region_pages, limits.max_pages)?,
            });
        }

        let mut occupied: BTreeSet<[i32; 3]> = BTreeSet::new();
        for (region_index, region) in scene.regions.iter().enumerate() {
            // Compare a sequential word scan plus occupied words with
            // probing every 16-cell page row. A straddling cell may occur
            // in either word; the page set already handles duplicates.
            let (words, repeats) = region.states.word_pattern();
            let bits = u64::from(region.states.bits());
            if repeats == 1
                && region.palette.first().is_some_and(BlockStateKey::is_air)
                && (words.len() as u64)
                    .saturating_add(scene.statistics.non_air.saturating_mul(64 / bits))
                    < region.volume() / 16
            {
                let [w, _, d] = region.size.map(u64::from);
                for (i, &word) in words.iter().enumerate() {
                    if word == 0 {
                        continue;
                    }
                    let start = i as u64 * 64;
                    for k in start / bits..(start + 64).div_ceil(bits).min(region.volume()) {
                        if region.palette[region.states.get(k) as usize].is_air() {
                            continue;
                        }
                        let local = [k % w, k / w / d, k / w % d];
                        let page = std::array::from_fn(|j| {
                            ((region.origin[j] + local[j] as i64) >> 4) as i32
                        });
                        if occupied.insert(page) && occupied.len() > limits.max_pages {
                            return Err(page_limit(limits.max_pages));
                        }
                    }
                }
                continue;
            }
            visit_region_pages(
                region,
                region_pages[region_index],
                limits.max_pages,
                |key| {
                    if occupied.len() == limits.max_pages && !occupied.contains(&key) {
                        return Err(page_limit(limits.max_pages));
                    }
                    occupied.insert(key);
                    Ok(())
                },
            )?;
        }

        // An occupied page still indexes every region that covers it. This keeps
        // overlap resolution exact even when a later region has only air there.
        let mut page_index: BTreeMap<[i32; 3], Vec<usize>> = BTreeMap::new();
        for page in occupied {
            let mut regions = Vec::new();
            for (region_index, (min, max)) in region_pages.iter().enumerate() {
                if (0..3).all(|axis| page[axis] >= min[axis] && page[axis] <= max[axis]) {
                    regions.push(region_index);
                }
            }
            page_index.insert(page, regions);
        }

        Ok(Self {
            scene,
            page_index,
            grid: None,
        })
    }

    pub fn resolve(&self, position: [i64; 3]) -> Option<ResolvedBlockRef<'a>> {
        let page = self.page_key(position)?;
        let regions = self.regions_for_page(page);
        for &region_index in regions.iter().rev() {
            let region = &self.scene.regions[region_index];
            if let Some(state) = region_state(region, position) {
                return Some(ResolvedBlockRef {
                    region_index,
                    state,
                });
            }
        }

        // Air-only pages are not meshed and therefore absent from the index.
        // Resolve them through the regions so the public lookup still returns
        // the air state rather than None.
        for (region_index, region) in self.scene.regions.iter().enumerate().rev() {
            if let Some(state) = region_state(region, position) {
                return Some(ResolvedBlockRef {
                    region_index,
                    state,
                });
            }
        }

        None
    }

    /// Regions whose bounding box covers `page`, in scene order.
    pub(crate) fn regions_for_page(&self, page: [i32; 3]) -> &[usize] {
        if let Some(grid) = &self.grid {
            return grid
                .index(page)
                .map(|i| &grid.owners[i])
                .filter(|&&id| id != usize::MAX)
                .map(std::slice::from_ref)
                .unwrap_or_default();
        }
        self.page_index.get(&page).map(Vec::as_slice).unwrap_or(&[])
    }

    pub fn page_key(&self, position: [i64; 3]) -> Option<[i32; 3]> {
        Some([
            i32::try_from(position[0].div_euclid(16)).ok()?,
            i32::try_from(position[1].div_euclid(16)).ok()?,
            i32::try_from(position[2].div_euclid(16)).ok()?,
        ])
    }

    pub fn pages(&self) -> usize {
        self.grid
            .as_ref()
            .map_or(self.page_index.len(), |g| g.count)
    }

    /// Page coordinates covered by any region, in deterministic order.
    pub fn page_keys(&self) -> impl Iterator<Item = [i32; 3]> + '_ {
        self.page_index
            .keys()
            .copied()
            .chain(self.grid.iter().flat_map(PageOwners::keys))
    }
}

/// Ensure the occupied block pages and their world origins fit the stream.
pub fn check_page_budget(scene: &Scene, limits: &MeshLimits) -> Result<(), MeshError> {
    let sparse_fits =
        scene.statistics.air != 0 && scene.statistics.non_air <= limits.max_pages as u64;

    // Region extents can overlap or contain empty pages. Their sum can only
    // prove that the budget fits; use the normal index to resolve ambiguous cases.
    let mut remaining = if sparse_fits {
        None
    } else {
        Some(limits.max_pages)
    };
    let mut needs_index = false;
    for region in &scene.regions {
        let (min, max) = region_page_bounds(region)?;
        for coords in [min, max] {
            crate::builder::page_origin_of(coords)?;
        }
        if let Some(budget) = remaining {
            let pages = (0..3).try_fold(1usize, |count, axis| {
                let extent =
                    usize::try_from(i64::from(max[axis]) - i64::from(min[axis]) + 1).ok()?;
                count.checked_mul(extent)
            });
            remaining = pages.and_then(|pages| budget.checked_sub(pages));
            needs_index |= remaining.is_none();
        }
    }
    if needs_index {
        return SceneBlockView::new(scene, limits).map(|_| ());
    }
    Ok(())
}

fn bbox_page_index(
    region_pages: &[([i32; 3], [i32; 3])],
    max_pages: usize,
) -> Result<BTreeMap<[i32; 3], Vec<usize>>, MeshError> {
    let mut page_index: BTreeMap<[i32; 3], Vec<usize>> = BTreeMap::new();
    for (region_index, (min, max)) in region_pages.iter().enumerate() {
        for x in min[0]..=max[0] {
            for y in min[1]..=max[1] {
                for z in min[2]..=max[2] {
                    let page = [x, y, z];
                    if !page_index.contains_key(&page) && page_index.len() >= max_pages {
                        return Err(page_limit(max_pages));
                    }
                    page_index.entry(page).or_default().push(region_index);
                }
            }
        }
    }
    Ok(page_index)
}

fn region_page_bounds(region: &Region) -> Result<([i32; 3], [i32; 3]), MeshError> {
    if region.size.contains(&0) {
        // Empty inclusive ranges also keep the dense index from adding a page.
        return Ok(([0; 3], [-1; 3]));
    }
    let min = [
        page_coord(region.origin[0])?,
        page_coord(region.origin[1])?,
        page_coord(region.origin[2])?,
    ];
    let mut max = [0; 3];
    for (axis, coord) in max.iter_mut().enumerate() {
        let end = region.origin[axis]
            .checked_add(i64::from(region.size[axis]) - 1)
            .ok_or_else(|| MeshError::coordinate("region bound overflow"))?;
        *coord = page_coord(end)?;
    }
    Ok((min, max))
}

/// Pages containing at least one non-air block in `region`.
///
/// Stop examining a page at its first non-air block. Empty runs in the common
/// zero-air encoding can be tested word-wise without decoding their indices.
pub fn visit_occupied_pages(
    region: &Region,
    max_pages: usize,
    visit: impl FnMut([i32; 3]) -> Result<(), MeshError>,
) -> Result<(), MeshError> {
    if region.size.contains(&0) {
        return Ok(());
    }
    visit_region_pages(region, region_page_bounds(region)?, max_pages, visit)
}
fn visit_region_pages(
    region: &Region,
    bounds: ([i32; 3], [i32; 3]),
    max_pages: usize,
    mut visit: impl FnMut([i32; 3]) -> Result<(), MeshError>,
) -> Result<(), MeshError> {
    let [size_x, size_y, size_z] = region.size.map(|s| s as usize);
    let mut count_pages = 0;
    if size_x == 0 || size_y == 0 || size_z == 0 {
        return Ok(());
    }

    let used = region.used_palette();
    let mut air = Vec::new();
    air.try_reserve_exact(used.len())
        .map_err(|_| MeshError::limit("page occupancy allocation failed"))?;
    air.extend(used.map(|(_, state)| state.is_air()));
    if air.iter().all(|&is_air| is_air) {
        return Ok(());
    }
    if !air.iter().any(|is_air| *is_air) {
        let (min, max) = bounds;
        let count = (0..3)
            .map(|axis| u64::try_from(max[axis] - min[axis] + 1).unwrap_or(u64::MAX))
            .try_fold(1u64, |total, value| total.checked_mul(value))
            .unwrap_or(u64::MAX);
        if count > max_pages as u64 {
            return Err(page_limit(max_pages));
        }
        for x in min[0]..=max[0] {
            for y in min[1]..=max[1] {
                for z in min[2]..=max[2] {
                    visit([x, y, z])?;
                }
            }
        }
        return Ok(());
    }

    let (min, max) = bounds;
    let local = |p, axis: usize| {
        let start = i64::from(p) * 16 - region.origin[axis];
        start.max(0) as u64..(start + 16).min(i64::from(region.size[axis])) as u64
    };
    let zero_is_air = region.used_palette_index(0).is_some_and(|index| air[index]);
    let bits = u64::from(region.states.bits());
    for py in min[1]..=max[1] {
        for pz in min[2]..=max[2] {
            for px in min[0]..=max[0] {
                let x = local(px, 0);
                let occupied = local(py, 1).any(|y| {
                    local(pz, 2).any(|z| {
                        let row = (y * size_z as u64 + z) * size_x as u64;
                        let start = row + x.start;
                        let end = (row + x.end).min(region.states.volume());
                        if start >= end {
                            return false;
                        }
                        if zero_is_air
                            && ((start * bits / 64) as usize..((end * bits).div_ceil(64)) as usize)
                                .all(|i| region.states.word(i) == 0)
                        {
                            return false;
                        }
                        (start..end).any(|i| {
                            let id = region.states.get(i) as usize;
                            region
                                .used_palette_index(id)
                                .is_some_and(|index| !air[index])
                        })
                    })
                });
                if occupied {
                    count_pages += 1;
                    if count_pages > max_pages {
                        return Err(page_limit(max_pages));
                    }
                    visit([px, py, pz])?;
                }
            }
        }
    }
    Ok(())
}

fn page_limit(max_pages: usize) -> MeshError {
    MeshError::page_limit(format!("mesh exceeds {max_pages} pages"))
}

fn region_state(region: &Region, position: [i64; 3]) -> Option<&BlockStateKey> {
    let palette_id = region_palette_id(region, position)?;
    region.palette.get(palette_id as usize)
}

/// Palette id at `position`, or `None` when the position is outside the
/// region or stores an id that the palette cannot name.
pub fn region_palette_id(region: &Region, position: [i64; 3]) -> Option<u32> {
    let local = [
        position[0].checked_sub(region.origin[0])?,
        position[1].checked_sub(region.origin[1])?,
        position[2].checked_sub(region.origin[2])?,
    ];

    for (axis, value) in local.iter().enumerate() {
        if *value < 0 || *value >= i64::from(region.size[axis]) {
            return None;
        }
    }

    let x = u64::try_from(local[0]).ok()?;
    let y = u64::try_from(local[1]).ok()?;
    let z = u64::try_from(local[2]).ok()?;
    let size_x = u64::from(region.size[0]);
    let size_z = u64::from(region.size[2]);
    let index = y
        .checked_mul(size_x)?
        .checked_mul(size_z)?
        .checked_add(z.checked_mul(size_x)?)?
        .checked_add(x)?;

    let palette_id = region.states.get(index);
    (usize::try_from(palette_id).ok()? < region.palette.len()).then_some(palette_id)
}

fn page_coord(value: i64) -> Result<i32, MeshError> {
    i32::try_from(value.div_euclid(16)).map_err(|_| {
        MeshError::coordinate(format!(
            "world coordinate {value} does not fit in i32 page space"
        ))
    })
}

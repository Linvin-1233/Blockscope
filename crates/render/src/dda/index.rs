use super::budget::Budget;
use blockscope_mesh::{MeshError, region_palette_id, visit_occupied_pages};
use blockscope_scene::Scene;

pub(super) type Pos = [i32; 3];
pub(super) type State = [u32; 2];
const SECTION_CELLS: usize = 4096;

pub(super) fn page(p: Pos) -> Pos {
    p.map(|n| n.div_euclid(16))
}
fn local(p: Pos) -> usize {
    let [x, y, z] = p.map(|n| n.rem_euclid(16) as usize);
    x + 16 * (z + 16 * y)
}
fn bit(p: Pos) -> u64 {
    let [x, y, z] = p.map(|n| n.rem_euclid(16) / 4);
    1u64 << (x + 4 * (z + 4 * y))
}

enum CellIds {
    Narrow(Box<[u8]>),
    Wide(Box<[u16]>),
}

impl CellIds {
    fn get(&self, index: usize) -> Option<u16> {
        match self {
            Self::Narrow(cells) => cells.get(index).copied().map(u16::from),
            Self::Wide(cells) => cells.get(index).copied(),
        }
    }

    fn iter(&self) -> impl Iterator<Item = u16> + '_ {
        let (narrow, wide): (&[u8], &[u16]) = match self {
            Self::Narrow(cells) => (cells, &[]),
            Self::Wide(cells) => (&[], cells),
        };
        narrow
            .iter()
            .copied()
            .map(u16::from)
            .chain(wide.iter().copied())
    }
}

struct Section {
    key: Pos,
    cells: CellIds,
    palette: Vec<State>,
    mask: u64,
}
impl Section {
    fn new(key: Pos) -> Self {
        Self {
            key,
            cells: CellIds::Narrow(Box::default()),
            palette: Vec::new(),
            mask: 0,
        }
    }
    fn at(&self, p: Pos) -> Option<State> {
        let slot = self.cells.get(local(p))?.checked_sub(1)?;
        self.palette.get(slot as usize).copied()
    }
}

fn encode_cells<T: Copy + TryFrom<u16>>(
    sorted: &[(u16, State)],
    palette: &mut Vec<State>,
    budget: &mut Budget,
) -> Result<Box<[T]>, MeshError> {
    let encode = |id| {
        T::try_from(id)
            .ok()
            .expect("chosen cell width fits local IDs")
    };
    let mut cells = Vec::new();
    budget.reserve(&mut cells, SECTION_CELLS)?;
    cells.resize(SECTION_CELLS, encode(0));
    for group in sorted.chunk_by(|a, b| a.1 == b.1) {
        budget.push(palette, group[0].1)?;
        let id = encode(palette.len() as u16);
        for &(i, _) in group {
            cells[usize::from(i)] = id;
        }
    }
    if cells.capacity() == cells.len() {
        return Ok(cells.into_boxed_slice());
    }

    // Shrinking excess capacity may allocate the slice before freeing the Vec.
    let old_bytes = cells.capacity() * size_of::<T>();
    budget.charge(cells.len() * size_of::<T>())?;
    let cells = cells.into_boxed_slice();
    budget.release(old_bytes);
    Ok(cells)
}

pub(super) struct Grid {
    refs: Vec<(Pos, Pos)>,
    sections: Vec<Section>,
    pub min: Pos,
    pub max: Pos,
}
impl Grid {
    pub fn new(scene: &Scene, max_pages: usize, budget: &mut Budget) -> Result<Self, MeshError> {
        let bounds = |p: [i64; 3]| -> Result<Pos, MeshError> {
            if p.iter()
                .any(|&v| v <= i64::from(i32::MIN) + 32 || v >= i64::from(i32::MAX) - 32)
            {
                return Err(MeshError::coordinate("DDA coordinate outside page range"));
            }
            Ok(p.map(|v| v as i32))
        };
        let mut grid = Self {
            refs: Vec::new(),
            sections: vec![],
            min: bounds(scene.bounds.max_exclusive)?,
            max: bounds(scene.bounds.min)?,
        };
        let mut keys = Vec::new();
        for region in &scene.regions {
            let scratch = region.used_palette().len();
            budget.charge(scratch)?;
            visit_occupied_pages(region, max_pages, |key| budget.push(&mut keys, key))?;
            budget.release(scratch);
        }
        keys.sort_unstable();
        keys.dedup();
        if keys.len() > max_pages {
            return Err(MeshError::page_limit("DDA section limit exceeded"));
        }
        budget.reserve(&mut grid.sections, keys.len())?;
        let mut covering = Vec::new();
        budget.reserve(&mut covering, scene.regions.len())?;
        let mut ids = Vec::new();
        budget.reserve(&mut ids, SECTION_CELLS)?;
        for &key in &keys {
            let base = key.map(|v| v * 16);
            covering.clear();
            for (ri, r) in scene.regions.iter().enumerate() {
                if (0..3).all(|a| {
                    r.origin[a] < base[a] as i64 + 16
                        && r.origin[a] + r.size[a] as i64 > base[a] as i64
                }) {
                    covering.push(ri);
                }
            }
            let mut section = Section::new(key);
            ids.clear();
            for i in 0..SECTION_CELLS as i32 {
                let p = [base[0] + i % 16, base[1] + i / 256, base[2] + i / 16 % 16];
                let state = covering.iter().rev().find_map(|&ri| {
                    let r = &scene.regions[ri];
                    region_palette_id(r, p.map(i64::from)).map(|id| [ri as u32, id])
                });
                if let Some([ri, id]) = state
                    && !scene.regions[ri as usize].palette[id as usize].is_air()
                {
                    let state = [ri, id];
                    ids.push((i as u16, state));
                    for (axis, value) in p.into_iter().enumerate() {
                        grid.min[axis] = grid.min[axis].min(value);
                        grid.max[axis] = grid.max[axis].max(value + 1);
                    }
                    section.mask |= bit(p);
                }
            }
            if ids.is_empty() {
                continue;
            }
            ids.sort_unstable_by_key(|v| v.1);
            // Zero is air, so the 256th distinct non-air state needs a wide cell.
            // Choose before allocating so the budget never carries a second cell array.
            let narrow_max = usize::from(u8::MAX);
            section.cells = if ids.len() > narrow_max
                && ids.chunk_by(|a, b| a.1 == b.1).nth(narrow_max).is_some()
            {
                CellIds::Wide(encode_cells(&ids, &mut section.palette, budget)?)
            } else {
                CellIds::Narrow(encode_cells(&ids, &mut section.palette, budget)?)
            };
            grid.sections.push(section);
        }
        budget.release_vec(keys);
        budget.release_vec(covering);
        budget.release_vec(ids);
        if grid.sections.is_empty() {
            grid.min = [0; 3];
            grid.max = [0; 3];
        }
        Ok(grid)
    }
    pub fn add_overhangs(
        &mut self,
        max_pages: usize,
        budget: &mut Budget,
        mut extent: impl FnMut(State) -> Result<(Pos, Pos), MeshError>,
    ) -> Result<(), MeshError> {
        let mut spans = vec![];
        for section in &self.sections {
            spans.clear();
            budget.reserve(&mut spans, section.palette.len())?;
            let mut any = false;
            for &state in &section.palette {
                let span = extent(state)?;
                any |= span != ([0; 3], [0; 3]);
                spans.push(span);
            }
            if !any {
                continue;
            }
            for (i, id) in section.cells.iter().enumerate() {
                if id == 0 {
                    continue;
                }
                let (low, high) = spans[id as usize - 1];
                if (low, high) == ([0; 3], [0; 3]) {
                    continue;
                }
                let local = [i % 16, i / 256, i / 16 % 16];
                let src: Pos = std::array::from_fn(|a| section.key[a] * 16 + local[a] as i32);
                let mut lo = src;
                let mut hi = src;
                let mut count = 1usize;
                for a in 0..3 {
                    let err = || MeshError::coordinate("DDA model bounds overflow");
                    lo[a] = src[a]
                        .checked_add(low[a])
                        .filter(|n| *n > i32::MIN + 32)
                        .ok_or_else(err)?;
                    hi[a] = src[a]
                        .checked_add(high[a])
                        .filter(|n| *n < i32::MAX - 32)
                        .ok_or_else(err)?;
                    count = count
                        .checked_mul(hi[a].abs_diff(lo[a]) as usize + 1)
                        .ok_or_else(super::budget::limit)?;
                    self.min[a] = self.min[a].min(lo[a]);
                    self.max[a] = self.max[a].max(hi[a] + 1);
                }
                let required = self
                    .refs
                    .len()
                    .checked_add(count - 1)
                    .ok_or_else(super::budget::limit)?;
                if required > self.refs.capacity() {
                    let cap = required.max(self.refs.capacity().saturating_mul(2));
                    budget.reserve(&mut self.refs, cap)?;
                }
                for x in lo[0]..=hi[0] {
                    for y in lo[1]..=hi[1] {
                        for z in lo[2]..=hi[2] {
                            if [x, y, z] != src {
                                self.refs.push(([x, y, z], src));
                            }
                        }
                    }
                }
            }
        }
        budget.release_vec(spans);
        self.refs.sort_unstable();
        let mut new_keys = vec![];
        for &(cell, _) in &self.refs {
            let key = page(cell);
            if self.section(key).is_none() && new_keys.last() != Some(&key) {
                budget.push(&mut new_keys, key)?;
            }
        }
        new_keys.sort_unstable();
        new_keys.dedup();
        let count = self
            .sections
            .len()
            .checked_add(new_keys.len())
            .ok_or_else(super::budget::limit)?;
        if count > max_pages {
            return Err(MeshError::page_limit("DDA overhang section limit exceeded"));
        }
        if !new_keys.is_empty() {
            budget.reserve(&mut self.sections, count)?;
            self.sections
                .extend(new_keys.iter().copied().map(Section::new));
            self.sections.sort_unstable_by_key(|s| s.key);
        }
        budget.release_vec(new_keys);
        for &(p, _) in &self.refs {
            let key = page(p);
            let i = self
                .sections
                .binary_search_by_key(&key, |s| s.key)
                .expect("registered overhang section");
            self.sections[i].mask |= bit(p);
        }
        Ok(())
    }
    pub fn extra(&self, p: Pos) -> impl Iterator<Item = Pos> + '_ {
        let start = self.refs.partition_point(|r| r.0 < p);
        self.refs[start..]
            .iter()
            .take_while(move |r| r.0 == p)
            .map(|r| r.1)
    }
    fn section(&self, key: Pos) -> Option<&Section> {
        self.sections
            .binary_search_by_key(&key, |s| s.key)
            .ok()
            .map(|i| &self.sections[i])
    }
    pub fn cell(&self, p: Pos) -> Option<State> {
        self.section(page(p))?.at(p)
    }
    // Along one axis, a long empty gap can be crossed without examining
    // millions of absent section keys. Other coordinates stay fixed.
    pub fn empty_run(&self, axis: usize, coordinate: i32, forward: bool) -> u32 {
        let span = self.max[axis].abs_diff(self.min[axis]);
        if span as usize <= self.sections.len().saturating_mul(32) {
            return 1;
        }
        let here = coordinate.div_euclid(16);
        self.sections
            .iter()
            .filter_map(|s| {
                let delta = if forward {
                    s.key[axis] - here
                } else {
                    here - s.key[axis]
                };
                u32::try_from(delta).ok()
            })
            .min()
            .unwrap_or(1)
            .max(1)
    }
    pub fn step(&self, p: Pos) -> i32 {
        match self.section(page(p)) {
            None => 16,
            Some(s) if s.mask & bit(p) == 0 => 4,
            _ => 1,
        }
    }
}

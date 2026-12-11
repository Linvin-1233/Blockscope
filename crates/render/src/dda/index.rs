use super::budget::Budget;
use blockscope_mesh::{MeshError, region_palette_id, visit_occupied_pages};
use blockscope_scene::Scene;

pub(super) type Pos = [i32; 3];
pub(super) type State = [u32; 2];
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
struct Section {
    key: Pos,
    cells: Vec<u16>,
    palette: Vec<State>,
    mask: u64,
}
impl Section {
    fn new(key: Pos) -> Self {
        Self {
            key,
            cells: Vec::new(),
            palette: Vec::new(),
            mask: 0,
        }
    }
    fn at(&self, p: Pos) -> Option<State> {
        let slot = self.cells.get(local(p))?.checked_sub(1)?;
        self.palette.get(slot as usize).copied()
    }
}
pub(super) struct Grid {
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
            sections: vec![],
            min: bounds(scene.bounds.min)?,
            max: bounds(scene.bounds.max_exclusive)?,
        };
        let mut keys = Vec::new();
        for region in &scene.regions {
            let scratch = region.palette.len();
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
        budget.reserve(&mut ids, 4096)?;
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
            for i in 0..4096 {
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
                    section.mask |= bit(p);
                }
            }
            if ids.is_empty() {
                continue;
            }
            ids.sort_unstable_by_key(|v| v.1);
            budget.reserve(&mut section.cells, 4096)?;
            section.cells.resize(4096, 0);
            for &(i, state) in &ids {
                if section.palette.last() != Some(&state) {
                    budget.push(&mut section.palette, state)?;
                }
                section.cells[i as usize] = section.palette.len() as u16;
            }
            grid.sections.push(section);
        }
        budget.release(
            keys.capacity() * size_of::<Pos>()
                + covering.capacity() * size_of::<usize>()
                + ids.capacity() * size_of::<(u16, State)>(),
        );
        Ok(grid)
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
    pub fn step(&self, p: Pos) -> i32 {
        match self.section(page(p)) {
            None => 16,
            Some(s) if s.mask & bit(p) == 0 => 4,
            _ => 1,
        }
    }
}

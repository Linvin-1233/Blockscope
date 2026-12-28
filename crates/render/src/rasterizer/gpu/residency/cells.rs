//! A ray is only a way to find promising occluders. Each cell references
//! real opaque rectangles; their rasterization, not the ray, proves coverage.
use super::super::indexed::Fallback;
use super::{PageRecords, ram::RamGeometry};
use std::collections::BTreeSet;

#[cfg(test)]
mod tests;

const CELL_COUNT: usize = 16 * 16 * 16;
type Faces = [u32; 6];

struct Cells {
    faces: Vec<Faces>,
}

impl Cells {
    fn new() -> Self {
        Self {
            faces: vec![[0; 6]; CELL_COUNT],
        }
    }

    fn fill(&mut self, page: &PageRecords, rows: &[[u32; 4]]) {
        self.faces.fill([0; 6]);
        let layer = &page.opaque;
        for &face in &layer.compact {
            if face.is_cutout() {
                continue;
            }
            let group = face.face_group();
            let lo = std::array::from_fn(|i| i32::from(face.origin[i]));
            let [u, v] = face.size.map(i32::from);
            let extent = match group / 2 {
                0 => [0, u, v],
                1 => [v, 0, u],
                _ => [v, u, 0],
            };
            self.add(
                group,
                lo,
                std::array::from_fn(|i| lo[i] + extent[i]),
                matches!(group, 0 | 2 | 5),
            );
        }
        if let Fallback::Indexed(quads, _) = &layer.fallback {
            let mut at = 0;
            let mut group = 0;
            layer.fallback.visit_positions(rows, |positions| {
                while group < 6 && at >= layer.fallback_ranges[group + 1].0 {
                    group += 1;
                }
                if group < 6 {
                    self.indexed(positions, group, quads[at as usize].flags);
                }
                at += 1;
            });
        }
    }

    fn indexed(&mut self, p: [[f32; 3]; 4], group: usize, flags: u8) {
        // Only a pure axis normal can be certified from face-group visibility.
        const NORMAL: [u8; 6] = [20, 22, 17, 25, 5, 37];
        if flags != NORMAL[group] << 2 {
            return;
        }
        let axis = group / 2;
        let u = (axis + 1) % 3;
        let v = (axis + 2) % 3;
        if p[0][axis] != p[2][axis] || p[0][u] == p[2][u] || p[0][v] == p[2][v] {
            return;
        }
        let corner = |a: usize, b: usize| {
            p[a][axis] == p[0][axis] && p[a][u] == p[b][u] && p[a][v] == p[2 - b][v]
        };
        if !(corner(1, 0) && corner(3, 2) || corner(1, 2) && corner(3, 0)) {
            return;
        }
        let mut lo = [0; 3];
        let mut hi = [0; 3];
        for i in 0..3 {
            let a = p[0][i] * 16.0;
            let b = p[2][i] * 16.0;
            lo[i] = a.min(b) as i32;
            hi[i] = a.max(b) as i32;
            if lo[i] as f32 != a.min(b) || hi[i] as f32 != a.max(b) {
                return;
            }
        }
        let reversed = (p[0][u] > p[2][u]) != (p[0][v] > p[2][v]);
        self.add(group, lo, hi, reversed);
    }

    fn add(&mut self, group: usize, lo: [i32; 3], hi: [i32; 3], reversed: bool) {
        let axis = group / 2;
        let u = (axis + 1) % 3;
        let v = (axis + 2) % 3;
        if lo.iter().any(|&a| a < 0) || hi.iter().any(|&a| a > 256) {
            return;
        }
        let mut cell = lo.map(|a| a / 16);
        cell[axis] = ((lo[axis] - (group & 1) as i32) / 16).clamp(0, 15);
        let local = |p: [i32; 3], i: usize| (p[i] - cell[i] * 16) as u32;
        let (x, y) = (local(lo, u), local(lo, v));
        let (r, b) = (local(hi, u), local(hi, v));
        // Never clip or round an overhang into an invented occluder.
        if r > 16 || b > 16 {
            return;
        }
        let index = cell[0] + 16 * (cell[1] + 16 * cell[2]);
        let old = &mut self.faces[index as usize][group];
        let area = (r - x) * (b - y);
        if *old != 0 {
            let field = |shift: u32| (*old >> shift) & 31;
            if area <= (field(15) - field(5)) * (field(20) - field(10)) {
                return;
            }
        }
        *old = local(lo, axis) | x << 5 | y << 10 | r << 15 | b << 20 | u32::from(reversed) << 27;
    }
}

pub(super) struct Grid {
    pub(super) base: [i32; 3],
    pub(super) size: [u32; 3],
    pub(super) data: Vec<u32>,
    pub(super) bounds: u32,
}

impl Grid {
    pub(super) fn page(&self, origin: [i32; 3]) -> usize {
        let [x, y, z]: [u32; 3] = std::array::from_fn(|i| (origin[i] - self.base[i]) as u32 / 16);
        (x + self.size[0] * (y + self.size[1] * z)) as usize
    }

    pub(super) fn build(
        ram: &RamGeometry,
        pages: &BTreeSet<[i32; 3]>,
        rows: &[[u32; 4]],
        budget: u64,
    ) -> Option<Self> {
        let mut min = [i32::MAX; 3];
        let mut max = [i32::MIN; 3];
        for page in pages {
            for i in 0..3 {
                min[i] = min[i].min(page[i]);
                max[i] = max[i].max(page[i]);
            }
        }
        let size: [u32; 3] = std::array::from_fn(|i| min[i].abs_diff(max[i]) + 1);
        if size.iter().any(|&n| n > 16) {
            return None;
        }
        let count = size.into_iter().product::<u32>() as usize;
        if count > 2 * pages.len() || (count * (CELL_COUNT + 6) * 4) as u64 > budget {
            return None;
        }
        let mut grid = Self {
            base: super::cull::page_origin(min),
            size,
            data: vec![0; count * (CELL_COUNT + 6)],
            bounds: (count * CELL_COUNT) as u32,
        };
        let mut cells = Cells::new();
        // A collision can only allocate another row or drop a hint. Compare
        // all six words before reusing a row, never a hash alone.
        let mut slots = vec![0; 1 << 18];
        let mut populated = 0;
        for &page in pages {
            let origin = super::cull::page_origin(page);
            let index = grid.page(origin);
            let at = index * CELL_COUNT;
            let records = ram.get(&origin)?;
            let bounds = grid.bounds as usize + index * 6;
            grid.data[bounds..bounds + 3].copy_from_slice(&records.min.map(f32::to_bits));
            grid.data[bounds + 3..bounds + 6].copy_from_slice(&records.max.map(f32::to_bits));
            if records
                .min
                .iter()
                .chain(&records.max)
                .any(|p| p.abs() > 256.)
            {
                return None;
            }
            cells.fill(records, rows);
            for (i, face) in cells.faces.iter().enumerate() {
                if *face == [0; 6] {
                    continue;
                }
                let mut h = 0u32;
                for &w in face {
                    h = (h ^ w).wrapping_mul(0x9e37_79b9);
                }
                let start = (h >> 14) as usize;
                for j in 0..8 {
                    let slot = &mut slots[(start + j) & ((1 << 18) - 1)];
                    if *slot == 0 {
                        if (grid.data.len() + 6) as u64 * 4 > budget {
                            break;
                        }
                        *slot = grid.data.len();
                        grid.data.extend_from_slice(face);
                    } else if grid.data[*slot..*slot + 6] != *face {
                        continue;
                    }
                    grid.data[at + i] = *slot as u32;
                    populated += 1;
                    break;
                }
            }
        }
        (populated > count * CELL_COUNT / 4).then_some(grid)
    }
}

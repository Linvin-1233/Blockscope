use super::{Cell, GRID, PAGE, PageGrid, PageInput, PaletteTables};

impl PageInput {
    /// Single-region interior including the one-cell halo. Rank and
    /// bounds are constant for every lookup, even across packed words.
    pub(super) fn interior(
        region: &blockscope_scene::Region,
        tables: &PaletteTables,
        origin: [i32; 3],
        mut rows: [u16; PAGE * PAGE],
    ) -> Self {
        let [x, y, z]: [u64; 3] =
            std::array::from_fn(|a| (i64::from(origin[a]) - region.origin[a] - 1) as u64);
        let [sx, _, sz] = region.size.map(u64::from);
        let mut grid = PageGrid::empty();
        let mut quad_offsets = [0; PAGE + 1];
        let mut work = 0usize;
        for ly in 0..GRID {
            for lz in 0..GRID {
                let start = x + sx * (z + lz as u64 + sz * (y + ly as u64));
                for lx in 0..GRID {
                    let cell = Cell {
                        region: 0,
                        palette: region.states.get(start + lx as u64),
                    };
                    let faces = grid.set([lx, ly, lz], cell, tables);
                    if (1..=PAGE).contains(&ly)
                        && (1..=PAGE).contains(&lz)
                        && (1..=PAGE).contains(&lx)
                    {
                        let bit = 1 << (lx - 1);
                        let row = &mut rows[(ly - 1) * PAGE + lz - 1];
                        if faces == 0 {
                            *row &= !bit;
                        } else if *row & bit != 0 {
                            work = work.saturating_add(faces);
                        }
                    }
                }
            }
            if ly <= PAGE {
                quad_offsets[ly] = work;
            }
        }
        Self {
            visible: Some(rows),
            origin,
            grid,
            single_region: true,
            quad_offsets,
        }
    }
}

// A surviving owner reads only the 3x3x3 neighbourhood. Expand its row
// before resolving any cells, including across page and region boundaries.
pub(super) fn halo(rows: &[u16; 256]) -> [u32; GRID * GRID] {
    let mut out = [0; GRID * GRID];
    for (i, &bits) in rows.iter().enumerate() {
        if bits == 0 {
            continue;
        }
        let x = u32::from(bits);
        let span = x | (x << 1) | (x << 2);
        let start = i / PAGE * GRID + i % PAGE;
        for y in 0..3 {
            for z in 0..3 {
                out[start + y * GRID + z] |= span;
            }
        }
    }
    out
}

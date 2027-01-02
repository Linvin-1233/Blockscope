//! Compile a surface palette and conservative column silhouettes. The original
//! models stay intact for linear filtering, which does not use this index.
use super::{FACE_WORDS, Model};
use std::ops::Range;

#[cfg(test)]
#[path = "spans/tests.rs"]
mod tests;

// Shared with drag_strips.wgsl. Each surface owns its basis, material
// selectors and four words for the frame's centroid depths and UV transform.
const SURFACES: usize = 32;
const SURFACE_WORDS: usize = 18;
const MASKS: usize = SURFACES * SURFACE_WORDS;
const ENTRY_WORDS: usize = 8 * 64;
const WORDS: usize = MASKS + 4 * ENTRY_WORDS + 3 * 512;

// One bit per height modulo 16. A collision can only add work: the fragment
// shader fetches the material, including air, at the actual unfolded height.
// A water cell contributes only to views that can see one of its faces.
fn silhouettes(cells: &[u32], [x, y, z]: [usize; 3], profiles: &mut [u32]) {
    let stride = x + 2;
    let plane = stride * (y + 2);
    let (columns, _) = profiles.as_chunks_mut::<3>();
    for k in 0..z {
        let row = &mut columns[k * x..(k + 1) * x];
        for j in 0..y {
            let start = (k + 1) * plane + (j + 1) * stride + 1;
            let bit = 1 << (j & 15);
            for (&word, column) in cells[start..start + x].iter().zip(row.iter_mut()) {
                if word < super::AIR {
                    for mask in column {
                        *mask |= bit | (bit << 16);
                    }
                } else if word >= super::WATER {
                    let faces = (word >> 18) & 63;
                    for (axis, mask) in column.iter_mut().enumerate() {
                        let pair = faces >> (2 * axis);
                        if pair & 1 != 0 {
                            *mask |= bit;
                        }
                        if pair & 2 != 0 {
                            *mask |= bit << 16;
                        }
                    }
                }
            }
        }
    }
}

pub(super) fn prepare(
    data: &mut Vec<u32>,
    cells: Range<usize>,
    first: usize,
    models: &mut [Option<Model>],
    max_words: usize,
) -> bool {
    let [x, y, z] = [data[4], data[5], data[6]];
    // Each projected descriptor has two 8-bit horizontal coordinates.
    if x > 255 || z > 255 {
        return false;
    }
    let base = data.len();
    let extra = 3 * (x * z) as usize;
    let scratch = (super::super::projection::strip_bytes(x, z) / 4) as usize;
    if base + extra + WORDS + scratch > max_words || data.try_reserve(extra + WORDS).is_err() {
        return false;
    }
    data.resize(base + extra, 0);
    if !compile(data, cells.clone(), first, models, max_words - scratch) {
        data.truncate(base);
        return false;
    }
    let (source, suffix) = data.split_at_mut(base);
    silhouettes(
        &source[cells],
        [x, y, z].map(|n| n as usize),
        &mut suffix[..extra],
    );
    true
}

#[derive(Clone, Copy, Default)]
struct Layout {
    start: usize,
    count: usize,
    secondary: u32,
}

#[derive(Default)]
struct Field {
    layouts: [Layout; 8],
    culls: [u32; SURFACES],
    count: usize,
}

impl Field {
    // A material may bind one or two tiles. A one-tile variant can share
    // any partition by binding the same tile in both slots. If two variants
    // disagree on the partition, the ordinary model table is required.
    fn add(&mut self, code: &mut [u32], group: usize, model: &[u32]) -> Option<u32> {
        let count = model[30].count_ones() as usize;
        let faces = model[104..104 + count * FACE_WORDS]
            .as_chunks::<FACE_WORDS>()
            .0;
        let first = faces[0][16] & 65535;
        let mut second = first;
        let mut secondary = 0;
        let layout = &mut self.layouts[group];
        let new = layout.count == 0;
        if new {
            if self.count + count > SURFACES {
                return None;
            }
            layout.start = self.count;
            layout.count = count;
            self.count += count;
        }
        for (i, face) in faces.iter().enumerate() {
            let id = face[16] & 65535;
            if id >= 128 {
                return None;
            }
            if id != first {
                if secondary != 0 && id != second {
                    return None;
                }
                secondary |= 1 << i;
                second = id;
            }
            let slot = layout.start + i;
            let q = &mut code[SURFACE_WORDS * slot..][..SURFACE_WORDS];
            let cull = (face[16] >> 18) & 7;
            if new {
                // Projection grouping proved the basis identical; shared_uv
                // proved the texture transform. Preserve even tiny rotations.
                q[..12].copy_from_slice(&face[..12]);
                // The low three bits select a tile after all variants agree.
                q[12] = (i as u32) << 3;
                q[13] = face[17];
                self.culls[slot] = cull;
            } else if q[13] != face[17] || self.culls[slot] != cull {
                return None;
            }
        }
        if secondary != 0 {
            if layout.secondary != 0 && layout.secondary != secondary {
                return None;
            }
            layout.secondary = secondary;
        }
        if new {
            // Group zero never describes a solid. Use its mask space for
            // the octants and the first projected key of each live layout.
            for i in 0..8 {
                code[MASKS + i] |= model[19 + i] << layout.start;
            }
            code[MASKS + 8 + group - 1] = ((layout.start + 1) * SURFACE_WORDS - 4) as u32;
            let culls = &self.culls[layout.start..layout.start + count];
            for hidden in 0..64 {
                let mut visible = 0;
                for (i, &cull) in culls.iter().enumerate() {
                    if (hidden << 1) & (1 << cull) == 0 {
                        visible |= 1 << (layout.start + i);
                    }
                }
                // Intersect neighbour occlusion with each entry class once,
                // including the unrestricted class for a corner or an inside start.
                for (entry, &accepted) in model[27..31].iter().enumerate() {
                    let index = MASKS + ENTRY_WORDS * entry + 64 * group + hidden;
                    code[index] = visible & (accepted << layout.start);
                }
            }
        }
        Some(first | (second << 7) | (faces[0][16] & (1 << 17)))
    }

    fn finish(&self, code: &mut [u32]) {
        for layout in self.layouts {
            for i in 0..layout.count {
                let op = (layout.start + i) * SURFACE_WORDS + 12;
                code[op] |= 7 * ((layout.secondary >> i) & 1);
            }
        }
    }
}

fn compile(
    data: &mut Vec<u32>,
    cells: Range<usize>,
    first: usize,
    models: &mut [Option<Model>],
    max_words: usize,
) -> bool {
    let base = data.len();
    if base + WORDS > max_words || data.try_reserve(WORDS).is_err() {
        return false;
    }
    data.resize(base + WORDS, 0);
    let (source, code) = data.split_at_mut(base);
    let mut field = Field::default();
    for (offset, model) in models.iter_mut().enumerate() {
        let Some(model) = model.as_mut().filter(|m| m.group != 0) else {
            continue;
        };
        let Some(op) = field.add(code, model.group as usize, &source[first + offset..]) else {
            data.truncate(base);
            return false;
        };
        model.material = op;
    }
    if field.count == 0 {
        data.truncate(base);
        return false;
    }
    field.finish(code);
    // Only rewrite the optional sheet suffix after every material qualified.
    // The three group bits, occlusion mask and AO index stay in place. Air,
    // water (including its 4-bit heights) and the halo retain their old tags.
    for word in &mut source[cells] {
        if *word < super::AIR {
            let model = models[(*word & 0x3fff) as usize].as_ref().unwrap();
            *word = (*word & !0x3fff) | model.material;
        }
    }
    true
}

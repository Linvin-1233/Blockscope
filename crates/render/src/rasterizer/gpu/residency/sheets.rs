//! Optional acceleration for short, dense transparent stacks. Keep the original
//! grid intact for filtering and adapters that decline the optional suffix.
use std::collections::HashMap;

#[path = "spans.rs"]
mod spans;

const AIR: u32 = 0xfe00_0000;
const WATER: u32 = 0xff00_0000;
const END: u32 = u32::MAX;
const MODEL_MASK: u32 = 0x00ff_ffff;
const LINK: u32 = 1 << 24;
const PROJECTION_WORDS: u32 = 104;
const FACE_WORDS: usize = 19;
// One word per face, four exact AO coefficients in units of 1/20.
const LIGHT_WORDS: usize = 32;
// Reserve group zero for fluids. Up to seven model groups can fit both
// centroid depths and an exact UV transform in the same 1024-word table.
const KEY_WORDS: usize = 16 * 32 * 2;
const AFFINE_GROUP_WORDS: usize = 32 * 4;

// The adapter can still be starting while the CPU builds this suffix.
// Don't publish its addresses until both the texture layout and the actual
// storage budget are known. A rejected suffix leaves the source grid intact.
pub(super) struct Cache {
    pub(super) start: usize,
    pub(super) mode: super::Layers,
    required_tiles: u32,
    addresses: [u32; 5],
}

impl Cache {
    pub(super) fn stage<T>(
        &self,
        data: &mut Vec<u32>,
        header: usize,
        limit: u64,
        tiles: u32,
        upload: impl FnOnce(&[u32]) -> Option<T>,
    ) -> Option<T> {
        if self.required_tiles > tiles || data.len() as u64 * 4 > limit {
            data.truncate(self.start);
            return None;
        }
        let original: [u32; 5] = data[header + 45..header + 50].try_into().unwrap();
        let [_, keys, _, projection, _] = self.addresses;
        let stride = if self.mode.affine() {
            AFFINE_GROUP_WORDS as u32
        } else {
            64
        };
        for group in 1..=data[header + 60] {
            let base = (projection + group * PROJECTION_WORDS) as usize + 8;
            data[base + 2] = keys + group * stride;
        }
        data[header + 45..header + 50].copy_from_slice(&self.addresses);
        let result = upload(data);
        if result.is_none() {
            // The driver can reject the pipeline after the copy was sent.
            // No centroid address may point into the discarded suffix.
            for group in 1..=data[header + 60] {
                let base = (projection + group * PROJECTION_WORDS) as usize + 8;
                data[base + 2] = 0;
            }
            data[header + 45..header + 50].copy_from_slice(&original);
            data.truncate(self.start);
        }
        result
    }
}

// A model index uses 14 bits relative to the first resident material, with
// four more for its projection group (or a fluid's height tuple) and six for
// neighbour visibility. The top byte selects a palette of corner lighting.
pub(super) fn prepare(data: &mut Vec<u32>, header: usize, limit: u64) -> Option<Cache> {
    let [x, y, z] = [data[4] as usize, data[5] as usize, data[6] as usize];
    let model_base = data[7];
    let stride = x + 2;
    let plane = stride * (y + 2);
    let count = plane * (z + 2);
    let start = data.len();
    let keys = start + count;
    let lights = keys + KEY_WORDS;
    let max_words = (limit / 4) as usize;
    if !(1..=15).contains(&data[header + 60]) || lights + LIGHT_WORDS + 4 > max_words {
        return None;
    }
    let cells = &data[8..header];
    let first = cells
        .iter()
        .filter(|&&cell| cell != 0)
        .map(|&cell| unpack(data, header, cell).0 & MODEL_MASK)
        .min()
        .unwrap_or(0);
    if first == 0 || data.try_reserve(count).is_err() {
        return None;
    }
    data.resize(keys, END);
    let (source, table) = data.split_at_mut(start);
    let mut palette = Palette::default();
    let projection = source[header + 59] - PROJECTION_WORDS;
    let mut models = vec![None; 1 << 14];
    for (row, cells) in source[8..header].chunks_exact(x).enumerate() {
        let base = (1 + row / y) * plane + (1 + row % y) * stride + 1;
        for (i, &cell) in cells.iter().enumerate() {
            if cell == 0 {
                table[base + i] = AIR;
                continue;
            }
            let (word, height) = unpack(source, header, cell);
            let id = word & MODEL_MASK;
            let offset = id - first;
            let Some(slot) = models.get_mut(offset as usize) else {
                data.truncate(start);
                return None;
            };
            if slot.is_none() {
                let m = header - 1 + id as usize;
                *slot = palette.model(source, m, projection);
            }
            let Some(model) = *slot else {
                data.truncate(start);
                return None;
            };
            let encoded = if model.group == 0 {
                palette.water(offset | (((word >> 25) & 63) << 18), height, source)
            } else {
                let owner = 8 + row * x + i;
                let mask = super::projection::hidden_faces(source, owner, id, x, x * y);
                palette.surface(offset | (mask << 18), model, source, owner, x, x * y)
            };
            let Some(encoded) = encoded else {
                data.truncate(start);
                return None;
            };
            table[base + i] = encoded;
        }
    }
    // Index zero is sampled for unlit materials, even in an all-unlit grid.
    if palette.lights.is_empty() {
        palette.lights.resize(LIGHT_WORDS, 0);
    }
    let heights = lights + palette.lights.len();
    let extra = KEY_WORDS + palette.lights.len() + palette.heights.len() * 4;
    if keys + extra > max_words || data.try_reserve(extra).is_err() {
        data.truncate(start);
        return None;
    }
    data.resize(lights, 0);
    data.extend(palette.lights);
    data.extend(palette.heights.into_iter().flatten());
    let mode = if palette.general_uv || data[header + 60] as usize >= KEY_WORDS / AFFINE_GROUP_WORDS
    {
        super::Layers::CachedSheets
    } else if spans::prepare(
        data,
        start..keys,
        header - 1 + first as usize,
        &mut models,
        max_words,
    ) {
        super::Layers::SpanField
    } else {
        super::Layers::AffineSheets
    };
    if mode != super::Layers::SpanField {
        super::skips::fill::<AIR>(&mut data[start..keys], stride, plane);
    }
    Some(Cache {
        start,
        mode,
        required_tiles: palette.required_tiles.max(1),
        addresses: [
            (start + plane + stride + 1 - 8) as u32,
            (keys - 8) as u32,
            model_base + first,
            projection,
            (heights - 8) as u32,
        ],
    })
}

fn unpack(data: &[u32], header: usize, cell: u32) -> (u32, u32) {
    if cell & LINK == 0 {
        (cell, 0)
    } else {
        let row = header + ((cell & MODEL_MASK) | ((cell & 0x7e00_0000) >> 1)) as usize;
        (data[row], data[row + 2])
    }
}

#[derive(Clone, Copy)]
struct Model {
    group: u32,
    stencil: Option<usize>,
    material: u32,
}

#[derive(Default)]
struct Palette {
    required_tiles: u32,
    general_uv: bool,
    stencils: Vec<Vec<u32>>,
    patterns: HashMap<(usize, u32), u32>,
    lights: Vec<u32>,
    heights: Vec<[u32; 4]>,
}

// The face basis alone does not determine the texture mapping. Match the
// projection's representative material and prove that the off-diagonal UV
// transform can be stored in half precision without rounding. Signed Q12
// endpoints on a 1/128 grid and their differences have magnitude < 16.
fn shared_uv(face: &[u32], representative: &[u32]) -> bool {
    let uv = &face[12..15];
    uv == &representative[12..15]
        && uv.iter().all(|word| word & 0x001f_001f == 0)
        && (uv[0] ^ uv[1]) & 0xffff == 0
        && (uv[0] ^ uv[2]) >> 16 == 0
}

impl Palette {
    fn model(&mut self, data: &[u32], offset: usize, projection: u32) -> Option<Model> {
        let model = &data[offset..];
        if model[0] & super::projection::GROUP_MASK == 0 {
            return Some(Model {
                group: 0,
                stencil: None,
                material: 0,
            });
        }
        let base = model[0] >> 4;
        let group = (base - projection) / PROJECTION_WORDS;
        let representative = data[base as usize + 9] as usize + 8;
        let count = model[30].count_ones() as usize;
        let faces = &model[104..104 + count * FACE_WORDS];
        let mut stencil = None;
        // Cache opaque winners too. A non-tile, tinted model or an oversized
        // lighting palette retains the original grid and general sampler.
        let faces = faces.as_chunks::<FACE_WORDS>().0;
        for (i, q) in faces.iter().enumerate() {
            if q[15] != u32::MAX || ((q[16] >> 16) & 3 == 2 && !bounded_centroids(q)) {
                return None;
            }
            if !self.general_uv && !shared_uv(q, &data[representative + i * FACE_WORDS..]) {
                self.general_uv = true;
            }
            self.required_tiles = self.required_tiles.max((q[16] & 65535) + 1);
        }
        let codes: Vec<_> = faces.iter().map(|q| q[18]).collect();
        if codes.iter().any(|&code| code != 0x1818_1818) {
            let index = self
                .stencils
                .iter()
                .position(|v| v == &codes)
                .unwrap_or_else(|| {
                    self.stencils.push(codes);
                    self.stencils.len() - 1
                });
            stencil = Some(index);
        }
        Some(Model {
            group,
            stencil,
            material: 0,
        })
    }

    fn water(&mut self, entry: u32, height: u32, data: &[u32]) -> Option<u32> {
        if self.heights.is_empty() {
            self.heights.push([0; 4]);
        }
        let mut index = 0;
        if height != 0 {
            let ptr = height as usize + 8;
            let h: [u32; 4] = data[ptr..ptr + 4].try_into().ok()?;
            if !h.iter().all(|&v| (0.0..=1.0).contains(&f32::from_bits(v))) {
                return None;
            }
            index = self.heights[1..].iter().position(|v| *v == h).map_or_else(
                || {
                    self.heights.push(h);
                    self.heights.len() - 1
                },
                |i| i + 1,
            );
        }
        let packed = WATER | ((index as u32) << 14) | entry;
        (index <= 15 && packed != END).then_some(packed)
    }

    fn surface(
        &mut self,
        entry: u32,
        model: Model,
        data: &[u32],
        owner: usize,
        x: usize,
        xy: usize,
    ) -> Option<u32> {
        let entry = entry | (model.group << 14);
        let Some(stencil) = model.stencil else {
            return Some(entry);
        };
        let mut pattern = 0;
        for z in [owner - xy, owner, owner + xy] {
            for row in [z - x, z, z + x] {
                for &word in &data[row - 1..=row + 1] {
                    pattern = (pattern << 1) | (word >> 31);
                }
            }
        }
        let key = (stencil, pattern);
        if let Some(&offset) = self.patterns.get(&key) {
            return Some(entry | offset);
        }
        let id = self.patterns.len() + 1;
        if id >= 254 {
            return None;
        }
        let offset = (id as u32) << 24;
        self.patterns.insert(key, offset);
        self.lights.resize((id + 1) * LIGHT_WORDS, 0);
        let dest = &mut self.lights[id * LIGHT_WORDS..];
        for (&code, levels) in self.stencils[stencil].iter().zip(dest) {
            // Zero distinguishes the no-AO case from interpolating four ones:
            // the latter still needs the exact floating-point dot product.
            if code == 0x1818_1818 {
                continue;
            }
            let probes = code.to_le_bytes();
            let f = (*probes.iter().min()? >> 2) as usize;
            let centers = [
                owner - x,
                owner + x,
                owner - xy,
                owner + xy,
                owner - 1,
                owner + 1,
            ];
            let center = *centers.get(f)?;
            let u = if f >= 4 { xy } else { 1 };
            let v = if f < 2 { xy } else { x };
            let mut corners = [0; 4];
            for (dest, probe) in corners.iter_mut().zip(probes) {
                let i = if probe & 1 == 0 {
                    center - u
                } else {
                    center + u
                };
                let j = if probe & 2 == 0 {
                    center - v
                } else {
                    center + v
                };
                let a = data[i] >> 31;
                let b = data[j] >> 31;
                let c = data[i + j - center] >> 31;
                let loss = if probe == 24 {
                    0
                } else if a & b != 0 {
                    3
                } else {
                    a + b + c
                };
                *dest = [20, 17, 14, 11][loss as usize];
            }
            *levels = u32::from_le_bytes(corners);
        }
        Some(entry | offset)
    }
}

// glass_key reconstructs tangents from reciprocal edges. In particular a
// degenerate edge does not necessarily invert back to the original vertex.
// Verify both triangle centroids before using the cell's depth as a bound.
fn bounded_centroids(q: &[u32]) -> bool {
    let edge = |i: usize| {
        let v = [q[i], q[i + 1], q[i + 2]].map(f32::from_bits);
        let norm = v.iter().map(|x| x * x).sum::<f32>();
        (0.25..=1e13).contains(&norm).then(|| v.map(|x| x / norm))
    };
    let (Some(u), Some(v)) = (edge(6), edge(9)) else {
        return false;
    };
    (0..3).all(|i| {
        let p = f32::from_bits(q[i + 3]);
        let range = -0.00001..=1.00001;
        range.contains(&(p + (2. * u[i] + v[i]) / 3.))
            && range.contains(&(p + (u[i] + 2. * v[i]) / 3.))
    })
}

#[test]
fn shared_uv_rejects_rotations_rounding_and_material_variants() {
    let mut face = [0; FACE_WORDS];
    // Decreasing U, increasing V and a nonzero origin.
    face[12..15].copy_from_slice(&[0x0100_1000, 0x1000_1000, 0x0100_ff00]);
    assert!(shared_uv(&face, &face));
    let mut other = face;
    other[14] = 0x0100_0000;
    assert!(!shared_uv(&other, &face));
    other[14] = 0x0100_0001;
    assert!(!shared_uv(&other, &other));
    other[14] = 0x0200_0000;
    assert!(!shared_uv(&other, &other));
    other[14] = face[14];
    other[13] = 0x1000_0800;
    assert!(!shared_uv(&other, &other));
}

#[test]
fn rejecting_an_optional_sheet_table_preserves_the_original_water_grid() {
    // One visible water cell, followed by its model and an unused group.
    let header = 8 + 27;
    let mut source = vec![0; header + 256];
    source[4..7].fill(3);
    source[7] = header as u32 - 9;
    source[8 + 13] = 66 | (63 << 25);
    source[header + 59] = (header + 128 - 8) as u32;
    source[header + 60] = 1;
    for (tiles, limit) in [(0, u64::MAX), (1, source.len() as u64 * 4)] {
        let mut data = source.clone();
        let cache = prepare(&mut data, header, u64::MAX).unwrap();
        assert!(
            cache
                .stage(&mut data, header, limit, tiles, |_| Some(()))
                .is_none()
        );
        assert_eq!(data, source);
    }
    let mut data = source.clone();
    let cache = prepare(&mut data, header, u64::MAX).unwrap();
    let result = cache.stage(&mut data, header, u64::MAX, 1, |staged| {
        assert_ne!(staged[header + 130], 0);
        assert!(staged[header + 45] as usize + 8 >= source.len());
        None::<()>
    });
    assert!(result.is_none());
    assert_eq!(data, source);
}

#[test]
fn thin_air_runs_stop_at_steps_and_at_the_outer_halo() {
    let (stride, plane) = (23, 23 * 7);
    let mut table = vec![END; plane * 6];
    for z in 1..5 {
        for y in 1..6 {
            for x in 1..22 {
                let i = z * plane + y * stride + x;
                table[i] = if z == 2 || (x == 10 && y == 3) {
                    0
                } else {
                    AIR
                };
            }
        }
    }
    super::skips::fill::<AIR>(&mut table, stride, plane);
    for (i, &word) in table.iter().enumerate() {
        if word >> 24 != AIR >> 24 {
            continue;
        }
        let span = |shift: u32| {
            let side = (word >> shift) as isize;
            -((side >> 4) & 15)..=(side & 15)
        };
        for z in span(16) {
            for y in span(8) {
                for x in span(0) {
                    let j = i.wrapping_add_signed(x + y * stride as isize + z * plane as isize);
                    assert_eq!(table[j] >> 24, AIR >> 24);
                }
            }
        }
    }
    // A one-cell gap between a wall and the grid border must still permit
    // a long horizontal skip, in both directions.
    let middle = table[plane + 2 * stride + 11];
    assert_eq!(middle & 15, 10);
    assert_eq!((middle >> 4) & 15, 10);
}

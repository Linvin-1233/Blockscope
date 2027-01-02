use super::super::instance;
use super::*;

// The first fluid style's texture/layer word has spare high bits. Unlike
// the model header it survives replacement by a projection address.
pub(super) const KEEP_SHARED_FACE: u32 = 1 << 31;

// Orthographic entry coordinates on each of the three possible near planes
// are affine in screen XY. Encode the fractional parts modulo one block, so
// the GPU can recover them with integer multiply-adds even far from zero.
// Splitting screen coordinates at 64 pixels bounds coefficient rounding.
pub(super) fn entry_planes(
    camera: &Camera,
    bounds: Bounds,
    width: u32,
    height: u32,
) -> [[u32; 3]; 15] {
    let forward = camera.forward();
    let right = camera.right();
    let up = camera.up();
    let extent = bounds.size();
    let start: [f64; 3] = std::array::from_fn(|a| camera.center()[a] - bounds.min[a] as f64 + 1.);
    let mut rows = [[0; 3]; 15];
    for a in 0..3 {
        if forward[a].abs() < 1e-8 {
            continue;
        }
        let face = if forward[a] < 0. {
            extent[a] as f64 + 2.
        } else {
            0.
        };
        for i in 0..3 {
            if i == a {
                continue;
            }
            let slope = forward[i] / forward[a];
            let dx = (right[i] - slope * right[a]) / camera.scale();
            let dy = (slope * up[a] - up[i]) / camera.scale();
            let origin = start[i]
                + (face - start[a]) * slope
                + (0.5 - width as f64 * 0.5) * dx
                + (0.5 - height as f64 * 0.5) * dy;
            for (j, v) in [origin, dx, dy, 64. * dx, 64. * dy].into_iter().enumerate() {
                rows[a * 5 + j][i] = (v.fract() * 4294967296.).round() as i64 as u32;
            }
        }
    }
    rows
}

pub(super) enum Source<'a> {
    Pages(&'a PageMesher<'a>),
    Shared(&'a PageMesher<'a>),
    Focus(&'a PageMesher<'a>, &'a super::super::navigation::Focus),
    Rows(rows::Rows<'a>),
}

impl Source<'_> {
    fn visit_voxels(
        &self,
        threads: u32,
        count: usize,
        mut visit: impl FnMut(
            [i32; 3],
            u32,
            &blockscope_mesh::ResolvedBlock,
            Option<(&blockscope_mesh::ResolvedBlock, bool, u32, [f32; 4])>,
            &dyn Fn(usize) -> [u8; 4],
        ),
    ) -> Option<()> {
        match self {
            Self::Focus(m, f) => m
                .visit_selected_voxels(threads, count, |p| f.includes(p), visit)
                .ok(),
            Self::Pages(m) | Self::Shared(m) => m.visit_voxels(threads, count, visit).ok(),
            Self::Rows(rows) => rows.visit(|id, b| visit([0; 3], id, b, None, &|i| b.ao_probes(i))),
        }
    }
}

const UNIFORM_BYTES: u64 = 128 << 20;
const SPARSE_BYTES: u64 = 1024 << 20;

impl PageResidencySession<'_> {
    pub(in crate::rasterizer::gpu) fn full_grid_possible(scene: &Scene) -> bool {
        let dims = scene.bounds.size();
        if dims.iter().any(|&n| n > 8192) {
            return false;
        }
        // Uniform tiles share their contents, so only the directory grows
        // with the extent. A regular sparse grid also stores occupied cells.
        let tiles = dims.map(|n| (n + 2).div_ceil(8)).iter().product::<u64>();
        if scene.statistics.air == 0 && scene.statistics.blocks.len() == 1 {
            tiles < UNIFORM_BYTES / 4
        } else {
            // Disjoint regions have distinct cells. Exclude buried fluids
            // from the lower bound; their surface masks are not known yet.
            let capacity = (SPARSE_BYTES / 4).saturating_sub(tiles);
            scene.statistics.non_air < capacity
                || ((scene.regions.len() > 1 || scene.statistics.non_air < SPARSE_BYTES / 4)
                    && scene
                        .statistics
                        .blocks
                        .iter()
                        .filter(|(state, _)| !blockscope_mesh::is_pure_fluid(state))
                        .map(|(_, count)| count)
                        .sum::<u64>()
                        < capacity)
        }
    }
}

pub(super) fn needs_tiles(dims: [u64; 3], budget: u64) -> bool {
    let cells = dims.map(|n| n + 2).into_iter().fold(1, u64::saturating_mul);
    cells > 1 << 24 || (cells + 8 + 2048 * 65) * 4 > budget
}

#[test]
fn narrow_strips_keep_direct_cell_addressing() {
    assert!(!needs_tiles([16384, 1, 1], 64 << 20));
    assert!(needs_tiles([16384, 64, 64], 64 << 20));
}

pub(super) fn encode(
    mesher: Source<'_>,
    scene: &Scene,
    frame_origin: [i32; 3],
    options: &RenderOptions,
    max_bytes: u64,
    suppressed: Option<&BTreeSet<[i64; 3]>>,
) -> Option<(Vec<u32>, bool)> {
    // Keep row and tile bookkeeping out of the ordinary per-voxel loop.
    if matches!(mesher, Source::Pages(_)) && scene.bounds.size().iter().all(|&n| n <= 8192) {
        encode_grid::<false>(mesher, scene, frame_origin, options, max_bytes, suppressed)
    } else {
        encode_grid::<true>(mesher, scene, frame_origin, options, max_bytes, suppressed)
    }
}

fn encode_grid<const SHARE: bool>(
    mesher: Source<'_>,
    scene: &Scene,
    frame_origin: [i32; 3],
    options: &RenderOptions,
    max_bytes: u64,
    suppressed: Option<&BTreeSet<[i64; 3]>>,
) -> Option<(Vec<u32>, bool)> {
    let bounds = scene.bounds;
    let dims = bounds.size();
    let rows = SHARE && matches!(mesher, Source::Rows(_));
    let focused = matches!(mesher, Source::Focus(..));
    if dims.iter().any(|&n| n > 65536)
        || (suppressed.is_none()
            && matches!(&mesher,Source::Pages(m) if m.page_origins().next().is_none()))
    {
        return None;
    }
    // Include the one-cell halo even when the scene ends at a page edge.
    let size = dims.map(|n| n as u32 + 2);
    let sparse = !rows && needs_tiles(dims, max_bytes);
    let shared = SHARE && sparse && !focused;
    let tiles = size.map(|n| n.div_ceil(8));
    let words = if rows {
        10
    } else {
        8u32.checked_add(
            u32::try_from(
                if sparse { tiles } else { size }
                    .map(u64::from)
                    .iter()
                    .product::<u64>(),
            )
            .ok()?,
        )?
    };
    let hidden_models = match &mesher {
        Source::Pages(m) | Source::Shared(m) | Source::Focus(m, _) => m.suppressed_models(),
        Source::Rows(_) => &[],
    };
    let uniform = !shared
        && hidden_models.is_empty()
        && suppressed.is_none_or(BTreeSet::is_empty)
        && sparse
        && scene.statistics.air == 0
        && scene.statistics.blocks.len() == 1;
    // One word per occupied cell is unavoidable unless regions share
    // tiles. Overlapping regions can count the same position twice.
    if sparse
        && !shared
        && !uniform
        && !focused
        && scene.regions.len() == 1
        && scene.statistics.non_air > max_bytes / 4
    {
        return None;
    }
    let limit = (if uniform {
        UNIFORM_BYTES
    } else if sparse {
        SPARSE_BYTES
    } else {
        112 << 20
    })
    .min(max_bytes)
        / 4;
    let cap = if sparse {
        limit
    } else {
        limit.min(u64::from(words) + (1 << 24) - 1)
    };
    if u64::from(words) + 2048 * 65 + if sparse { 65536 } else { 0 } > cap {
        return None;
    }
    let [x, y, z] = bounds.min;
    let base = [x.try_into().ok()?, y.try_into().ok()?, z.try_into().ok()?];
    let offset = instance::page_offset(base, frame_origin).map(|v| v - 1.);
    let mut data = Vec::new();
    data.try_reserve_exact(limit as usize).ok()?;
    data.resize(words as usize, 0u32);
    data[..3].copy_from_slice(&offset.map(f32::to_bits));
    data[4..7].copy_from_slice(&size);
    data[7] = words - 9;
    if sparse {
        data.resize(words as usize + 65536, 0);
    }
    // A rotated model can sit a few nanoblocks behind a water face.
    // Keep the signed corner offsets local: world f32 positions erase
    // them and make the strict opaque/translucent depth test a tie.
    let offset_base = data.len();
    data.resize(offset_base + 2048 * 65, 0);
    let mut recesses = std::collections::HashMap::new();
    let mut row_models = if rows { vec![0; 65536] } else { vec![] };
    let mut uniform_word = 0;
    let mut models = vec![0u32; 65536];
    let keep_shared: BTreeSet<u32> = match &mesher {
        Source::Pages(m) | Source::Shared(m) | Source::Focus(m, _) => {
            m.self_visible_states().collect()
        }
        Source::Rows(r) => r
            .scene
            .statistics
            .blocks
            .keys()
            .enumerate()
            .filter_map(|(i, s)| (!s.culls_same_state()).then_some(i as u32))
            .collect(),
    };
    let mut spill = vec![0u32; 65536];
    let mut heights = std::collections::HashMap::new();
    let mut fits = true;
    let mut replay = false;
    let mut large_glass = false;
    let mut separate_fluids = true;
    let mut bricks = Vec::new();
    if sparse {
        bricks
            .try_reserve_exact((limit - u64::from(words)) as usize)
            .ok()?;
    }
    let mut cache = shared.then(rows::SharedTiles::default);
    let mut first = size;
    let mut end = [0; 3];
    let mut slot = |data: &mut [u32],
                    bricks: &mut Vec<u32>,
                    cache: &mut Option<rows::SharedTiles>,
                    x: u32,
                    y: u32,
                    z: u32|
     -> Option<usize> {
        if !sparse {
            if suppressed.is_some() {
                for (a, c) in [x, y, z].into_iter().enumerate() {
                    first[a] = first[a].min(c);
                    end[a] = end[a].max(c + 1);
                }
            }
            return Some((8 + x + size[0] * (y + size[1] * z)) as usize);
        }
        let tile = (8 + x / 8 + tiles[0] * (y / 8 + tiles[1] * (z / 8))) as usize;
        if SHARE && let Some(cache) = cache {
            cache.edit(tile, data, bricks, limit as usize)?;
        } else if data[tile] == 0 {
            if data.len() + bricks.len() + 512 > limit as usize {
                return None;
            }
            data[tile] = bricks.len() as u32 + 1;
            bricks.resize(bricks.len() + 512, 0);
        }
        Some((data[tile] - 1 + x % 8 + 8 * (y % 8 + 8 * (z % 8))) as usize)
    };
    let direct = !SHARE && !uniform && hidden_models.is_empty() && suppressed.is_none();
    mesher.visit_voxels(
        options.threads,
        if uniform { 1 } else { usize::MAX },
        // The palette and page visitors share this callback. Keep its
        // temporary geometry storage in the page loop, not in a call per cell.
        #[inline(always)]
        |p, state, block, fluid, probes| {
            if !fits {
                return;
            }
            // A buried pure fluid has no model, visible fluid face or
            // AO contribution. Leave any overhang link in the cell intact.
            if fluid.is_some_and(|(_, pure, mask, _)| pure && mask == 0) && !block.occludes() {
                return;
            }
            let Some(model) = models.get_mut(state as usize) else {
                fits = false;
                return;
            };
            // A dry owner with no spills can usually write the palette word
            // directly. Preserve links already installed by neighbouring faces.
            if direct && fluid.is_none() && *model != 0 && spill[state as usize] & !(1 << 13) == 0 {
                let [x, y, z] = std::array::from_fn(|a| (p[a] - base[a]) as u32 + 1);
                let Some(i) = slot(&mut data, &mut bricks, &mut cache, x, y, z) else {
                    fits = false;
                    return;
                };
                let cell = if sparse { &mut bricks[i] } else { &mut data[i] };
                if *cell == 0 {
                    *cell = *model | (u32::from(block.occludes()) << 31);
                    return;
                }
            }
            let hidden = (!hidden_models.is_empty()
                && hidden_models.binary_search(&p.map(i64::from)).is_ok())
                || suppressed.is_some_and(|set| set.contains(&p.map(i64::from)));
            replay |= fluid.is_some();
            separate_fluids &= fluid.is_none_or(|(_, pure, ..)| pure);
            if *model == 0 {
                let faces = if fluid.is_some_and(|(_, pure, ..)| pure) {
                    &[][..]
                } else {
                    &block.model.quads[..]
                };
                let groups = faces.len().div_ceil(32);
                if faces.len() > 256
                    || data.len() + 19 + 85 * groups + faces.len() * 19 > cap as usize
                {
                    fits = false;
                    return;
                }
                *model = if sparse {
                    data[words as usize + state as usize] = data.len() as u32 - 8;
                    state + 1
                } else {
                    data.len() as u32 - words + 1
                };
                // On a single-axis entry only the near plane can contribute.
                // Multiple patches on that plane all have the same ray time.
                let shell = faces.iter().all(|q| {
                    (0..3).any(|a| {
                        q.normal[a].abs() == 1.
                            && q.normal[(a + 1) % 3] == 0.
                            && q.normal[(a + 2) % 3] == 0.
                            && q.vertices.iter().all(|p| {
                                p[a] == if q.normal[a] < 0. { 0. } else { 16. }
                                    && p.iter().all(|v| (0.0..=16.).contains(v))
                            })
                    })
                });
                let header = data.len();
                data.push(groups as u32 | u32::from(shell) << 31);
                for face in blockscope_mesh::FaceDirection::ALL {
                    let style = fluid.map_or(block, |(style, ..)| style);
                    let template = style.model.quads.iter().find(|q| q.face == face);
                    let texture = template.map_or(blockscope_mesh::NO_TEXTURE, |q| q.texture);
                    let tint = template
                        .filter(|_| texture != blockscope_mesh::NO_TEXTURE)
                        .map_or(style.color, |q| q.tint);
                    let shade = if template.is_none_or(|q| q.shade) {
                        options.lighting.face_shade(face.normal())
                    } else {
                        1.
                    };
                    data.extend([
                        u32::from_le_bytes(tint.to_array()),
                        u32::from(texture)
                            | (template
                                .and_then(|q| q.layer)
                                .unwrap_or(style.layer)
                                .index() as u32)
                                << 16,
                        shade.to_bits(),
                    ]);
                }
                if keep_shared.contains(&state) {
                    data[header + 2] |= KEEP_SHARED_FACE;
                }
                // Each view octant can rule out faces whose normal always
                // points away. Oblique candidates still get the exact dot test.
                for group in faces.chunks(32) {
                    for octant in 0..8 {
                        let mut mask = 0u32;
                        for (i, face) in group.iter().enumerate() {
                            // Rotated axial faces can have tiny residual components.
                            // The shader bypasses this mask for grazing directions.
                            let largest = face.normal.map(f32::abs).into_iter().fold(0., f32::max);
                            if (0..3).any(|a| {
                                let n = face.normal[a];
                                if n.abs() < largest * 0.00001 {
                                    return false;
                                }
                                if octant & (1 << a) == 0 {
                                    n < 0.
                                } else {
                                    n > 0.
                                }
                            }) {
                                mask |= 1 << i;
                            }
                        }
                        data.push(mask);
                    }
                    // Only the entry plane can be hit on the outside of
                    // a cell. Neighbour probes only need extended faces.
                    let mut candidates = [0u32; 5];
                    for (i, face) in group.iter().enumerate() {
                        let extended = face
                            .vertices
                            .iter()
                            .flatten()
                            .any(|v| !(0.0..=16.0).contains(v));
                        let axis = (0..3).find(|&a| {
                            face.normal[a].abs() == 1.
                                && face
                                    .vertices
                                    .iter()
                                    .all(|p| p[a] == if face.normal[a] < 0. { 0. } else { 16. })
                        });
                        for (a, mask) in candidates.iter_mut().enumerate() {
                            if extended || a == 3 || (a < 3 && axis.is_none_or(|n| n == a)) {
                                *mask |= 1 << i;
                            }
                        }
                    }
                    data.extend(candidates);
                    for axis in 0..3 {
                        // The first and last bins include geometry outside
                        // the cell, so neighbour probes can use them too.
                        let mut ranges = [0u32; 24];
                        for (i, face) in group.iter().enumerate() {
                            let values = face.vertices.map(|v| v[axis]);
                            let low = values.into_iter().fold(f32::INFINITY, f32::min);
                            let high = values.into_iter().fold(f32::NEG_INFINITY, f32::max);
                            for k in 0..12 {
                                if k == 0 || high >= k as f32 * (16. / 12.) - 0.001 {
                                    ranges[k] |= 1 << i;
                                }
                                if k == 11 || low <= (k + 1) as f32 * (16. / 12.) + 0.001 {
                                    ranges[k + 12] |= 1 << i;
                                }
                            }
                        }
                        data.extend(ranges);
                    }
                }
                for (i, q) in faces.iter().enumerate() {
                    replay |=
                        q.layer.unwrap_or(block.layer) == blockscope_mesh::RenderLayer::Translucent;
                    let mut lo = [1; 3];
                    let mut hi = [1; 3];
                    for v in q.vertices {
                        for a in 0..3 {
                            if v[a] < -0.00001 {
                                lo[a] = 0;
                            }
                            if v[a] > 16.00001 {
                                hi[a] = 2;
                            }
                            if !(-16.00001..=32.00001).contains(&v[a]) {
                                fits = false;
                            }
                        }
                    }
                    for z in lo[2]..=hi[2] {
                        for y in lo[1]..=hi[1] {
                            for x in lo[0]..=hi[0] {
                                spill[state as usize] |= 1 << (x + 3 * y + 9 * z);
                            }
                        }
                    }
                    let color = if q.texture == blockscope_mesh::NO_TEXTURE {
                        block.color
                    } else {
                        q.tint
                    };
                    data.extend(q.normal.map(f32::to_bits));
                    data.extend(q.vertices[0].map(|v| (v / 16.).to_bits()));
                    for corner in [1, 3] {
                        let edge: [f32; 3] = std::array::from_fn(|a| {
                            (q.vertices[corner][a] - q.vertices[0][a]) / 16.
                        });
                        let len2 = edge.iter().map(|v| v * v).sum::<f32>().max(1e-12);
                        data.extend(edge.map(|v| (v / len2).to_bits()));
                    }
                    for corner in [0, 1, 3] {
                        let [u, v] = blockscope_mesh::encode_uv(q.uv[corner]);
                        data.push(u32::from(u as u16) | (u32::from(v as u16) << 16));
                    }
                    data.push(u32::from_le_bytes(color.to_array()));
                    let mut recess = 0;
                    if let Some(a) = (0..3).find(|&a| q.normal[a].abs() > 0.99999) {
                        let sign = q.normal[a].signum();
                        let plane = if sign > 0. { 16. } else { 0. };
                        let d = q.vertices.map(|v| (plane - v[a]) * sign);
                        if d.iter().any(|v| *v > 0.) && d.iter().all(|v| v.abs() < 0.0001) {
                            let bits = q.vertices.map(|v| v[a].to_bits());
                            let next = recesses.len() + 1;
                            let slot = *recesses.entry((a, bits)).or_insert(next);
                            if slot >= 2048 {
                                fits = false;
                                return;
                            }
                            if slot == next {
                                let start = offset_base + slot * 65;
                                data[start] = a as u32;
                                for k in 0..16 {
                                    let local = (base[a].rem_euclid(16) as usize + k + 15) % 16;
                                    let local = local as f32;
                                    let depth = q.vertices.map(|v| {
                                        ((local + plane / 16.) - (local + v[a] / 16.)) * sign
                                    });
                                    let at = start + 1 + k * 4;
                                    data[at..at + 4].copy_from_slice(&depth.map(f32::to_bits));
                                }
                            }
                            recess = slot as u32;
                        }
                    } else if q.normal[1] == 0.
                        && (q.normal[0].abs() - q.normal[2].abs()).abs() < 0.00001
                        && q.vertices[0][1] == q.vertices[3][1]
                        && q.vertices.iter().all(|v| {
                            let distance = if q.normal[0] * q.normal[2] > 0. {
                                v[0] + v[2] - 16.
                            } else {
                                v[0] - v[2]
                            };
                            distance.abs() < 0.0001
                        })
                    {
                        // Coincident crossed plants can differ by much less
                        // than an ulp at the distance of the ray hit.
                        let a = q.vertices[0];
                        let b = q.vertices[3];
                        let bits = [a[0], a[2], b[0], b[2]].map(|v| (v / 16.).to_bits());
                        let next = recesses.len() + 1;
                        let slot = *recesses.entry((3, bits)).or_insert(next);
                        if slot >= 2048 {
                            fits = false;
                            return;
                        }
                        if slot == next {
                            let start = offset_base + slot * 65;
                            data[start] = 3;
                            for k in 0..16 {
                                for (i, coord) in bits.iter().enumerate() {
                                    let axis = (i % 2) * 2;
                                    let local =
                                        ((base[axis].rem_euclid(16) as usize + k + 15) % 16) as f32;
                                    data[start + 1 + 4 * k + i] =
                                        ((local + f32::from_bits(*coord)) - local).to_bits();
                                }
                            }
                        }
                        recess = slot as u32;
                    }
                    data.push(
                        u32::from(q.texture)
                            | (q.layer.unwrap_or(block.layer).index() as u32) << 16
                            | q.cullface.map_or(0, |f| f as u32 + 1) << 18
                            | recess << 21,
                    );
                    let shade = if q.shade {
                        options.lighting.face_shade(q.normal)
                    } else {
                        1.
                    };
                    data.push(shade.to_bits());
                    let ao = if options.lighting == crate::LightingProfile::FlatV1 {
                        [24; 4]
                    } else {
                        probes(i)
                    };
                    // Probe indices use only five bits of each byte.
                    let large = q.layer.unwrap_or(block.layer)
                        == blockscope_mesh::RenderLayer::Translucent
                        && (0..3).any(|a| {
                            let v = q.vertices.map(|p| p[a]);
                            v.into_iter().fold(f32::NEG_INFINITY, f32::max)
                                - v.into_iter().fold(f32::INFINITY, f32::min)
                                > 16.
                        });
                    large_glass |= large;
                    data.push(u32::from_le_bytes(ao) | (u32::from(large) << 31));
                }
            }

            let word = *model
                | (fluid.map_or(0, |(_, _, mask, _)| mask) << 25)
                | (u32::from(block.occludes()) << 31);
            if rows {
                fits &= spill[state as usize] & !(1 << 13) == 0;
                row_models[state as usize] = word;
                return;
            }
            let [x, y, z]: [u32; 3] = std::array::from_fn(|a| (p[a] - base[a]) as u32 + 1);
            if uniform {
                if fluid.is_some() || spill[state as usize] & !(1 << 13) != 0 {
                    fits = false;
                }
                uniform_word = word;
                return;
            }
            if SHARE && let Some(cache) = &mut cache {
                cache.begin(p, &mut data, &mut bricks);
            }
            let Some(own) = slot(&mut data, &mut bricks, &mut cache, x, y, z) else {
                fits = false;
                return;
            };
            let mut entry = if sparse { bricks[own] } else { data[own] };
            // Bit 24 selects a sparse row for cells with overhangs.
            // Keep the AO occupancy bit directly readable on every cell.
            const LINK: u32 = 1 << 24;
            let link = |index: u32| LINK | (index & (LINK - 1)) | ((index & !(LINK - 1)) << 1);
            let row_index = |entry: u32| (entry & (LINK - 1)) | ((entry & 0x7e000000) >> 1);
            if let Some((_, _, _, h)) = fluid
                && h != [1.; 4]
            {
                if data.len() + 7 > cap as usize {
                    fits = false;
                    return;
                }
                let bits = h.map(f32::to_bits);
                // The map only deduplicates records. Existing links point
                // directly into data and remain valid across cache resets.
                if heights.len() == 65536 {
                    heights.clear();
                }
                let pointer = *heights.entry(bits).or_insert_with(|| {
                    let address = data.len() as u32 - 8;
                    data.extend(bits);
                    address
                });
                if entry & LINK == 0 {
                    entry = link(data.len() as u32 - words);
                    data.extend([0; 3]);
                }
                let row = row_index(entry) as usize + words as usize;
                data[row + 2] = pointer;
            }
            // The center bit never links to a neighbour. Hide only the
            // replaced model, preserving its water, culling and AO state.
            if hidden {
                if entry & LINK == 0 {
                    if data.len() + 3 > cap as usize {
                        fits = false;
                        return;
                    }
                    entry = link(data.len() as u32 - words);
                    data.extend([0; 3]);
                }
                data[row_index(entry) as usize + words as usize + 1] |= 1 << 13;
            }
            if entry & LINK != 0 {
                let row = row_index(entry) as usize + words as usize;
                data[row] = word;
                entry |= word & (1 << 31);
            } else {
                entry = word;
            }
            if sparse {
                bricks[own] = entry;
            } else {
                data[own] = entry;
            }
            if hidden {
                return;
            }
            let mut mask = spill[state as usize] & !(1 << 13);
            while mask != 0 {
                let k = mask.trailing_zeros();
                mask &= mask - 1;
                let Some(dest) = slot(
                    &mut data,
                    &mut bricks,
                    &mut cache,
                    x + k % 3 - 1,
                    y + k / 3 % 3 - 1,
                    z + k / 9 - 1,
                ) else {
                    fits = false;
                    return;
                };
                let mut entry = if sparse { bricks[dest] } else { data[dest] };
                if entry & LINK == 0 {
                    if data.len() + 3 > cap as usize {
                        fits = false;
                        return;
                    }
                    let start = data.len() as u32 - words;
                    data.push(entry);
                    data.push(0);
                    data.push(0);
                    entry = (entry & (1 << 31)) | link(start);
                    if sparse {
                        bricks[dest] = entry;
                    } else {
                        data[dest] = entry;
                    }
                }
                let row = words + row_index(entry);
                data[row as usize + 1] |= 1 << (26 - k);
            }
        },
    )?;
    if let Some(mut cache) = cache {
        cache.finish(&mut data, &mut bricks);
    }
    if uniform && fits && uniform_word != 0 {
        let room = limit as usize - data.len();
        super::uniform_tiles::fill(
            scene,
            tiles,
            &mut data[8..words as usize],
            &mut bricks,
            uniform_word,
            room,
        )?;
    }
    if !fits || data.len() + bricks.len() > limit as usize {
        return None;
    }
    if sparse {
        super::distance::pack(tiles, &mut data[8..words as usize], &bricks);
    }
    data[3] = data.len() as u32 - 9;
    if !sparse && suppressed.is_some() {
        data[offset_base + 63] = u32::from(end != [0; 3]);
        // In a mixed dense grid the brick pointer addresses the occupied
        // box instead. Include spill cells and conservative rounding slack.
        if data.len() + 6 > limit as usize {
            return None;
        }
        data.extend(first.map(|x| (x as f32 - 1.).to_bits()));
        data.extend(end.map(|x| (x as f32 + 1.).to_bits()));
    }
    data.append(&mut bricks);
    drop(bricks);
    data[offset_base + 64] = u32::from(replay) | (u32::from(large_glass) << 1);
    if !sparse && !rows && suppressed.is_none() && super::drag::layers::stacked(scene) {
        data[offset_base + 64] |= 4;
    }
    if let Source::Rows(rows) = mesher {
        data[offset_base + 63] = rows::ROWS;
        rows.append(&mut data, &row_models, limit as usize)?;
    } else if !sparse && !focused && suppressed.is_none() {
        let stacked = data[offset_base + 64] & 4 != 0;
        if !stacked || (!SHARE && separate_fluids && hidden_models.is_empty()) {
            super::drag::projection::append(&mut data, &models, limit as usize);
        }
    }
    Some((data, sparse))
}

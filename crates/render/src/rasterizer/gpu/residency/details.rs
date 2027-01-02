//! Preorder BVHs. A missed node jumps directly past its descendants. Separate
//! roots let opaque geometry set the depth limit before glass is sorted.
use super::*;
use blockscope_entity_mesh::PreparedSceneStream;
use blockscope_mesh::{BillboardMode, RenderLayer};
use std::collections::HashMap;

#[cfg(test)]
#[path = "detail_work.rs"]
mod work;

#[derive(Clone)]
struct Face<const N: usize> {
    lo: [f32; 3],
    hi: [f32; 3],
    words: [u32; N],
}

// Encode the two varying axes of a rectangle. Unlike a triangle test the
// plane intersection does not divide by the area of a nearly flat strip.
fn rectangle(p: [[f32; 3]; 4], normal: [f32; 3]) -> u32 {
    let axis = |v: [f32; 3]| {
        let a = v.iter().position(|&x| x != 0.)?;
        (v[(a + 1) % 3] == 0. && v[(a + 2) % 3] == 0.).then_some(a as u32)
    };
    let Some(n) = axis(normal) else { return 0 };
    let Some(s) = axis(std::array::from_fn(|i| p[1][i] - p[0][i])) else {
        return 0;
    };
    let Some(t) = axis(std::array::from_fn(|i| p[3][i] - p[0][i])) else {
        return 0;
    };
    if n == s
        || n == t
        || s == t
        || (0..3).any(|i| p[2][i] != if i == s as usize { p[1][i] } else { p[3][i] })
    {
        return 0;
    }
    (1 | n << 1 | s << 3 | t << 5) << 21
}

#[test]
fn overlapping_sheets_are_partitioned_by_depth_from_either_end() {
    // Width dominates the bounds, and the centres drift sideways independently
    // of depth. A spatial split along the longest side visits the entire stack.
    let mut faces: Vec<_> = (0..4096)
        .map(|i| {
            let x = (i % 31) as f32;
            let z = i as f32 / 4096.;
            let mut words = [0; 27];
            words[24] = u32::from_le_bytes([3; 4]);
            words[25] = i;
            Face {
                lo: [x, 0., z],
                hi: [x + 100., 90., z],
                words,
            }
        })
        .collect();
    let mut data = vec![0; 8];
    emit(&mut data, &mut faces, Some(u32::MAX), None);
    for (leaf, end) in [(&faces[..4], 0), (&faces[4092..], 4095)] {
        let ids: Vec<_> = leaf.iter().map(|f| f.words[25]).collect();
        assert!(ids.contains(&end), "nearest {end} missing from {ids:?}");
    }
}

fn emit<const N: usize>(
    data: &mut Vec<u32>,
    faces: &mut [Face<N>],
    reverse_exit: Option<u32>,
    sweep: Option<usize>,
) -> u32 {
    emit_tree(data, faces, reverse_exit, sweep, &mut [], [false; 3])
}

fn emit_tree<const N: usize>(
    data: &mut Vec<u32>,
    faces: &mut [Face<N>],
    reverse_exit: Option<u32>,
    sweep: Option<usize>,
    subtrees: &mut [Vec<u32>],
    descending: [bool; 3],
) -> u32 {
    if faces.is_empty() {
        return 0;
    }
    if N == 6 && faces.len() == 1 && faces[0].words[3] == 0 {
        // A zero model pointer links an already built spatial subtree.
        let start = data.len();
        let subtree = std::mem::take(&mut subtrees[faces[0].words[0] as usize]);
        data.extend_from_slice(&subtree[8..]);
        let mut i = start;
        while i < data.len() {
            data[i + 6] += start as u32 - 8;
            i += 8 + 25 * data[i + 7] as usize;
        }
        return 0;
    }
    let mut lo = [f32::INFINITY; 3];
    let mut hi = [f32::NEG_INFINITY; 3];
    let mut spans = [0.; 3];
    let direction = |f: &Face<N>| {
        if N != 27 {
            return 6;
        }
        if f.words[23] & (1 << 21) == 0 {
            return 6;
        }
        let a = (f.words[23] >> 22) & 3;
        a * 2 + (f.words[15 + a as usize] >> 31)
    };
    let mut normals = 0u32;
    for f in faces.iter() {
        if reverse_exit.is_some() {
            normals |= 1 << direction(f);
        }
        for a in 0..3 {
            lo[a] = lo[a].min(f.lo[a]);
            hi[a] = hi[a].max(f.hi[a]);
            spans[a] += f.hi[a] - f.lo[a];
        }
    }
    let node = data.len();
    data.extend(lo.map(f32::to_bits));
    data.extend(hi.map(f32::to_bits));
    data.extend([0, normals << 8]);
    if let Some(exit) = reverse_exit {
        data.extend([exit, 0]);
    }
    let mut split = 0;
    let instance = |f: &Face<N>| N == 6 || f.words[24] == u32::MAX;
    if faces.len() == 1 && instance(&faces[0]) {
        data[node + 7] |= 255;
        data.extend_from_slice(&faces[0].words[..6]);
    } else if faces.len() <= 4 && !faces.iter().any(instance) {
        data[node + 7] |= faces.len() as u32;
        for face in faces {
            // PageBuilder supplies full ambient light on every entity
            // vertex. The shader still interpolates the three weights.
            debug_assert_eq!(face.words[24], 0x03030303);
            data.extend_from_slice(&face.words[..24]);
            data.push(face.words[25] | (face.words[24] << 30));
        }
    } else {
        // Split along the axis with the least overlap relative to its extent.
        // A stack of broad faces can have almost no extent on that axis.
        let score = |a: usize| {
            let extent = hi[a] - lo[a];
            if reverse_exit.is_none() && N != 6 {
                extent
            } else {
                extent / (spans[a] + 0.000001)
            }
        };
        let axis = sweep.unwrap_or_else(|| {
            (0..3)
                .max_by(|&a, &b| score(a).total_cmp(&score(b)))
                .unwrap()
        });
        let sweep = sweep.or_else(|| {
            (N != 6 && reverse_exit.is_some() && score(axis) * faces.len() as f32 > 64.)
                .then_some(axis)
        });
        split = axis as u32;
        let mid = if sweep.is_some() && normals.count_ones() > 1 {
            // Separate broad planes from their narrow edges. Otherwise every
            // ray through the middle tests all four sides of every sheet.
            // Visit negative normals first in forward traversal and
            // positive normals first in reverse traversal.
            let first = if normals & (2 << (2 * axis)) != 0 {
                2 * axis as u32 + 1
            } else {
                (normals & !(1 << (2 * axis))).trailing_zeros()
            };
            let mut n = 0;
            for i in 0..faces.len() {
                if direction(&faces[i]) == first {
                    faces.swap(n, i);
                    n += 1;
                }
            }
            n
        } else {
            // Keep spatially separated models together. Median splits can
            // put unrelated limbs in a leaf spanning the gap between them.
            let mut mid = 0;
            if reverse_exit.is_none() {
                let center = lo[axis] + hi[axis];
                for i in 0..faces.len() {
                    if faces[i].lo[axis] + faces[i].hi[axis] < center {
                        faces.swap(mid, i);
                        mid += 1;
                    }
                }
            }
            if mid.min(faces.len() - mid) * 4 < faces.len() {
                mid = faces.len() / 2;
                faces.select_nth_unstable_by(mid, |a, b| {
                    (a.lo[axis] + a.hi[axis]).total_cmp(&(b.lo[axis] + b.hi[axis]))
                });
            }
            mid
        };
        let (left, right) = faces.split_at_mut(mid);
        let (left, right) = if descending[axis] {
            (right, left)
        } else {
            (left, right)
        };
        let first = data.len() as u32 - 8;
        emit_tree(data, left, reverse_exit, sweep, subtrees, descending);
        if reverse_exit.is_some() {
            data[node + 9] = data.len() as u32 - 8;
        }
        emit_tree(
            data,
            right,
            reverse_exit.map(|_| first),
            sweep,
            subtrees,
            descending,
        );
    }
    data[node + 6] = data.len() as u32 - 8;
    split
}

pub(super) fn append(
    data: &mut Vec<u32>,
    sparse: bool,
    source: &PreparedSceneStream<'_>,
    origin: [i32; 3],
    options: &RenderOptions,
    budget: u64,
) -> Result<Bounds, RenderError> {
    let header = data[7] as usize + 9 + if sparse { 65536 } else { 0 } + 45;
    let mut roots = Vec::with_capacity(source.report.entities.by_kind.display as usize);
    let mut glass = Vec::new();
    if source.report.entities.quads >= 1 << 30 {
        return Err(RenderError::unavailable(
            "supplemental BVH exceeds navigation buffer budget",
        ));
    }
    let (expanded, placements) = instances(
        data, source, origin, options, budget, &mut roots, &mut glass,
    )?;
    let words_needed =
        data.len() as u64 + 22 * roots.len() as u64 + 26 * glass.len() as u64 + 34 * expanded;
    if words_needed * 4 > budget {
        return Err(RenderError::unavailable(
            "supplemental BVH exceeds navigation buffer budget",
        ));
    }
    let workers = blockscope_parallel::Workers::new(blockscope_scene::worker_count(0, usize::MAX));
    let mut arena = vec![
        Face {
            lo: [0.; 3],
            hi: [0.; 3],
            words: [0; 27]
        };
        expanded as usize
    ];
    let mut orders = vec![0; placements];
    let special = std::sync::atomic::AtomicBool::new(false);
    source
        .map_uninstanced_oriented(
            &workers,
            &mut arena,
            &mut orders,
            |order, page, q, model, orientation| {
                if source.textures.entity_texture_pass(q.texture).is_some() {
                    special.store(true, std::sync::atomic::Ordering::Relaxed);
                }
                let mut p = q
                    .positions
                    .map(|v| std::array::from_fn(|a| (v[a] - f64::from(page[a])) as f32));
                let mut normal = q.normal.map(|v| v as f32);
                let mut base = super::super::super::instance::page_offset(page, origin);
                let mut mode = 0;
                if model.is_some() || q.billboard != BillboardMode::None {
                    mode = match q.billboard {
                        BillboardMode::Vertical => 2,
                        BillboardMode::Horizontal => 3,
                        _ => 1,
                    };
                    let pivot = if let Some(model) = model {
                        normal = model.normal;
                        p = model.offsets;
                        model.pivot
                    } else {
                        let center = std::array::from_fn::<_, 3, _>(|i| {
                            p.iter().map(|v| v[i]).sum::<f32>() * 0.25
                        });
                        let half = |j: usize| {
                            (0..3)
                                .map(|a| (p[j][a] - p[0][a]).powi(2))
                                .sum::<f32>()
                                .sqrt()
                                * 0.5
                        };
                        let (x, y) = (half(1), half(3));
                        p = [[-x, -y, 0.], [x, -y, 0.], [x, y, 0.], [-x, y, 0.]];
                        normal = [0., 0., 1.];
                        center
                    };
                    for a in 0..3 {
                        base[a] += pivot[a];
                    }
                }
                let mut lo = [f32::INFINITY; 3];
                let mut hi = [f32::NEG_INFINITY; 3];
                for v in p {
                    let r = v.iter().map(|x| x * x).sum::<f32>().sqrt();
                    for a in 0..3 {
                        lo[a] = lo[a].min(base[a] + if mode == 0 { v[a] } else { -r });
                        hi[a] = hi[a].max(base[a] + if mode == 0 { v[a] } else { r });
                    }
                }
                let mut words = [0; 27];
                words[..3].copy_from_slice(&base.map(f32::to_bits));
                for (i, v) in p.iter().enumerate() {
                    words[3 + i * 3..6 + i * 3].copy_from_slice(&v.map(f32::to_bits));
                }
                words[15..18].copy_from_slice(&normal.map(f32::to_bits));
                for (i, [u, v]) in q.uv.map(blockscope_mesh::encode_uv).into_iter().enumerate() {
                    words[18 + i] = u as u16 as u32 | ((v as u16 as u32) << 16);
                }
                words[22] = u32::from_le_bytes(q.color);
                let lit = options.lighting == crate::LightingProfile::SimpleAoV1;
                words[23] = u32::from(q.texture)
                    | (q.layer.index() as u32) << 16
                    | mode << 18
                    | u32::from(lit && q.shade) << 20;
                // Carry the angles until the parallel batches join.
                if let Some(orientation) = orientation {
                    words[24] = orientation.angle.to_bits();
                    words[26] = orientation.parent_pitch.to_bits();
                }
                if mode == 0 && q.layer == RenderLayer::Translucent {
                    words[23] |= rectangle(p, normal);
                }
                if (0..3).any(|a| hi[a] - lo[a] > 1.) {
                    words[23] |= 1 << 28;
                }
                words[25] = order as u32;
                Face { lo, hi, words }
            },
        )
        .map_err(|e| RenderError::invalid(e.to_string()))?;
    // Both material runs share the same original submission index.
    for root in &mut roots {
        root.words[4] = orders[root.words[4] as usize];
    }
    for face in &mut glass {
        face.words[4] = orders[face.words[4] as usize];
    }
    drop(orders);
    if special.into_inner() {
        return Err(RenderError::unavailable(
            "dragon texture passes require special depth and blending",
        ));
    }
    // Partition one arena in place. The destination slot is temporary;
    // restore the common ambient light word before encoding the leaves.
    let mut bins = HashMap::new();
    let mut counts = Vec::<usize>::new();
    let mut last = None;
    let mut extra_words = 0;
    arena.retain_mut(|face| {
        // Keep the common leaf stride. Constrained displays use the normal
        // slot for a pointer to the normal and the stored angle's sin/cos.
        let pitch = f32::from_bits(face.words[26]);
        if (face.words[23] >> 18) & 3 >= 2 || pitch != 0. {
            let angle = f64::from(f32::from_bits(face.words[24])).to_radians();
            let (sin, cos) = angle.sin_cos();
            let offset = data.len() as u32 - 8;
            data.extend_from_slice(&face.words[15..18]);
            extra_words += 3;
            if pitch != 0. {
                let (s, c) = f64::from(pitch).to_radians().sin_cos();
                data.extend([(s as f32).to_bits(), (c as f32).to_bits()]);
                extra_words += 2;
                face.words[23] |= 1 << 29;
            }
            face.words[15..18].copy_from_slice(&[
                offset,
                (sin as f32).to_bits(),
                (cos as f32).to_bits(),
            ]);
        }
        face.words[24] = 0x03030303;
        if (face.words[23] >> 16) & 3 == RenderLayer::Translucent.index() as u32 {
            glass.push(face.clone());
            return false;
        }
        let key =
            std::array::from_fn::<_, 3, _>(|a| ((face.lo[a] + face.hi[a]) / 32.).floor() as i32);
        let id = match last {
            Some((k, id)) if k == key => id,
            _ => {
                let id = *bins.entry(key).or_insert_with(|| {
                    counts.push(0);
                    counts.len() - 1
                });
                last = Some((key, id));
                id
            }
        };
        counts[id] += 1;
        face.words[24] = id as u32;
        true
    });
    if (words_needed + extra_words) * 4 > budget {
        return Err(RenderError::unavailable(
            "supplemental BVH exceeds navigation buffer budget",
        ));
    }
    let mut at = 0;
    let mut offsets: Vec<_> = counts
        .iter()
        .map(|&n| {
            let i = at;
            at += n;
            i
        })
        .collect();
    at = 0;
    for (id, &count) in counts.iter().enumerate() {
        at += count;
        while offsets[id] < at {
            let i = offsets[id];
            let dest = arena[i].words[24] as usize;
            arena[i].words[24] = 0x03030303;
            arena.swap(i, offsets[dest]);
            offsets[dest] += 1;
        }
    }
    // The first offset row is reserved. Entry planes occupy its first 45 words.
    data[header] = data.len() as u32 - 8;
    // Visit the near side first for the opening view. The order is only a
    // pruning hint; later rotations still use world bounds and depth ties.
    let descending = Camera::new(&source.render_bounds, options)?
        .forward()
        .map(|v| v < 0.);
    let mut rest = arena.as_mut_slice();
    let mut jobs = Vec::new();
    for count in counts {
        let (faces, next) = rest.split_at_mut(count);
        jobs.push(faces);
        rest = next;
    }
    let mut trees = workers.map(jobs, |_, faces| {
        let mut words = Vec::with_capacity(8 + 34 * faces.len());
        words.resize(8, 0);
        emit_tree(&mut words, faces, None, None, &mut [], descending);
        words
    });
    drop(arena);
    roots.extend(trees.iter().enumerate().map(|(i, page)| Face {
        lo: std::array::from_fn(|a| f32::from_bits(page[8 + a])),
        hi: std::array::from_fn(|a| f32::from_bits(page[11 + a])),
        words: [i as u32, 0, 0, 0, 0, 0],
    }));
    data.reserve(trees.iter().map(Vec::len).sum::<usize>() + 22 * (roots.len() - trees.len()));
    emit_tree(data, &mut roots, None, None, &mut trees, descending);
    data[header + 1] = data.len() as u32 - 8;
    // The last four words of the reserved row follow the ray intercept.
    if !glass.is_empty() {
        let axis = emit(data, &mut glass, Some(u32::MAX), None);
        data[header + 16] = 1 + axis;
    }
    data[header + 2] = data.len() as u32 - 8;
    // The two roots also cover the full rotation of each billboard, whereas
    // the camera framing bounds only include its original orientation.
    let mut bounds = source.render_bounds;
    for pair in data[header..header + 3].windows(2) {
        if pair[0] == pair[1] {
            continue;
        }
        let root = 8 + pair[0] as usize;
        for (a, base) in origin.into_iter().enumerate() {
            let world = |i| f64::from(base) + f64::from(f32::from_bits(data[i]));
            bounds.min[a] = bounds.min[a].min(world(root + a).floor() as i64);
            bounds.max_exclusive[a] =
                bounds.max_exclusive[a].max(world(root + a + 3).ceil() as i64);
        }
    }
    Ok(bounds)
}

// A leaf references a shared run of quads plus a translation and the
// original submission order. Split mixed models into opaque and glass runs.
#[allow(clippy::too_many_arguments)]
fn instances(
    data: &mut Vec<u32>,
    source: &PreparedSceneStream<'_>,
    origin: [i32; 3],
    options: &RenderOptions,
    budget: u64,
    roots: &mut Vec<Face<6>>,
    glass: &mut Vec<Face<27>>,
) -> Result<(u64, usize), RenderError> {
    let mut expanded = source.report.entities.quads;
    let mut models = HashMap::new();
    let mut positions = HashMap::new();
    let limit = budget.min(1 << 30) / 4;
    let mut placements = 0;
    for (page, pos, quads) in source.display_instances() {
        // Reproduce PageBuilder's page-local rounding before intersection.
        // The same offset in another page reuses the vertex table.
        let local = std::array::from_fn::<_, 3, _>(|a| (pos[a] - f64::from(page[a])).to_bits());
        let vertices = *positions.entry((quads.as_ptr(), local)).or_insert_with(|| {
            let start = data.len() as u32 - 8;
            for q in quads {
                for v in q.positions {
                    for a in 0..3 {
                        data.push(((v[a] + pos[a] - f64::from(page[a])) as f32).to_bits());
                    }
                }
            }
            start
        });
        let runs = models.entry(quads.as_ptr()).or_insert_with(|| {
            [false, true].map(|glass| {
                let ptr = data.len();
                data.push(0);
                let mut lo = [f32::INFINITY; 3];
                let mut hi = [f32::NEG_INFINITY; 3];
                for (i, q) in quads.iter().enumerate() {
                    if (q.layer == RenderLayer::Translucent) != glass {
                        continue;
                    }
                    data[ptr] += 1;
                    let p = q.positions.map(|v| v.map(|c| c as f32));
                    let normal = q.normal.map(|v| v as f32);
                    data.extend([0; 3]);
                    for v in p {
                        for a in 0..3 {
                            lo[a] = lo[a].min(v[a]);
                            hi[a] = hi[a].max(v[a]);
                        }
                        data.extend(v.map(f32::to_bits));
                    }
                    data.extend(normal.map(f32::to_bits));
                    data.extend(q.uv.map(|uv| {
                        let [u, v] = blockscope_mesh::encode_uv(uv);
                        u as u16 as u32 | ((v as u16 as u32) << 16)
                    }));
                    let mut flags = u32::from(q.texture)
                        | (q.layer.index() as u32) << 16
                        | u32::from(
                            options.lighting == crate::LightingProfile::SimpleAoV1 && q.shade,
                        ) << 20;
                    if glass {
                        flags |= rectangle(p, normal);
                        if (0..3).any(|a| p.iter().any(|v| (v[a] - p[0][a]).abs() > 1.)) {
                            flags |= 1 << 28;
                        }
                    }
                    data.extend([u32::from_le_bytes(q.color), flags, i as u32 | 3 << 30]);
                }
                (data[ptr] != 0).then_some((ptr as u32 - 8, lo, hi))
            })
        });
        let base: [f32; 3] = std::array::from_fn(|a| (pos[a] - f64::from(origin[a])) as f32);
        let [x, y, z] = super::super::super::instance::page_offset(page, origin).map(f32::to_bits);
        for (layer, run) in runs.iter().enumerate() {
            if let Some((ptr, lo, hi)) = run {
                let lo = std::array::from_fn(|a| base[a] + lo[a]);
                let hi = std::array::from_fn(|a| base[a] + hi[a]);
                let placement = [x, y, z, *ptr, placements as u32, vertices];
                if layer == 0 {
                    roots.push(Face {
                        lo,
                        hi,
                        words: placement,
                    });
                } else {
                    let mut words = [0; 27];
                    words[..6].copy_from_slice(&placement);
                    words[24] = u32::MAX;
                    glass.push(Face { lo, hi, words });
                }
            }
        }
        if data.len() as u64 + 26 * (roots.len() + glass.len()) as u64 > limit {
            return Err(RenderError::unavailable(
                "display instances exceed navigation buffer budget",
            ));
        }
        expanded -= quads.len() as u64;
        placements += 1;
    }
    Ok((expanded, placements))
}

// Intercept on the dominant axis plane through the nearest integral point
// to a face. As for block entry, keep fractions modulo one to avoid losing
// the low bits when a tiny item lies hundreds of blocks from the camera.
pub(super) fn intercept(camera: &Camera, origin: [i32; 3], width: u32, height: u32) -> [u32; 13] {
    let dir = camera.forward();
    let axis = (0..3)
        .max_by(|&a, &b| dir[a].abs().total_cmp(&dir[b].abs()))
        .unwrap();
    let center = std::array::from_fn::<_, 3, _>(|i| camera.center()[i] - f64::from(origin[i]));
    let mut words = [0; 13];
    words[0] = axis as u32;
    for j in 0..2 {
        let i = (axis + j + 1) % 3;
        let slope = dir[i] / dir[axis];
        let dx = (camera.right()[i] - slope * camera.right()[axis]) / camera.scale();
        let dy = (slope * camera.up()[axis] - camera.up()[i]) / camera.scale();
        let start = center[i] - slope * center[axis]
            + (0.5 - f64::from(width) * 0.5) * dx
            + (0.5 - f64::from(height) * 0.5) * dy;
        for (k, v) in [start, dx, dy, 64. * dx, 64. * dy, slope]
            .into_iter()
            .enumerate()
        {
            words[1 + 2 * k + j] = (v.fract() * 4294967296.).round() as i64 as u32;
        }
    }
    words
}

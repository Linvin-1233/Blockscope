//! Preorder BVHs. A missed node jumps directly past its descendants. Separate
//! roots let opaque geometry set the depth limit before glass is sorted.
use super::*;
use blockscope_entity_mesh::PreparedSceneStream;
use blockscope_mesh::{BillboardMode, RenderLayer};
use std::ops::ControlFlow;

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
            let mut words = [0; 26];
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
    emit_tree(data, faces, reverse_exit, sweep, &[])
}

fn emit_tree<const N: usize>(
    data: &mut Vec<u32>,
    faces: &mut [Face<N>],
    reverse_exit: Option<u32>,
    sweep: Option<usize>,
    pages: &[Vec<u32>],
) -> u32 {
    if faces.is_empty() {
        return 0;
    }
    if N == 1 && faces.len() == 1 {
        // Splice the page root in place of the leaf. The last miss jumps
        // directly to the next page, just like any other preorder subtree.
        let start = data.len();
        data.extend_from_slice(&pages[faces[0].words[0] as usize][8..]);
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
        if N != 26 {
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
    if faces.len() <= if N == 26 { 4 } else { 1 } {
        data[node + 7] |= faces.len() as u32;
        for face in faces {
            if N == 26 {
                // PageBuilder supplies full ambient light on every entity
                // vertex. The shader still interpolates the three weights.
                debug_assert_eq!(face.words[24], 0x03030303);
                data.extend_from_slice(&face.words[..24]);
                data.push(face.words[25] | (face.words[24] << 30));
            } else {
                data.extend(face.words);
            }
        }
    } else {
        // Split along the axis with the least overlap relative to its extent.
        // A stack of broad faces can have almost no extent on that axis.
        let score = |a: usize| {
            let extent = hi[a] - lo[a];
            if reverse_exit.is_none() && N != 5 {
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
            (N != 5 && reverse_exit.is_some() && score(axis) * faces.len() as f32 > 64.)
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
            if N == 26 && reverse_exit.is_none() && faces.len() < 65536 {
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
        let first = data.len() as u32 - 8;
        emit_tree(data, left, reverse_exit, sweep, pages);
        if reverse_exit.is_some() {
            data[node + 9] = data.len() as u32 - 8;
        }
        emit_tree(data, right, reverse_exit.map(|_| first), sweep, pages);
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
) -> Result<(), RenderError> {
    let header = data[7] as usize + 9 + if sparse { 65536 } else { 0 } + 45;
    if source.report.entities.quads >= 1_000_000
        && let Some(items) = source.display_instances()
    {
        return instances(data, header, items, origin, options, budget);
    }
    let workers = blockscope_parallel::Workers::new(blockscope_scene::worker_count(0, usize::MAX));
    let mut trees = Vec::new();
    let mut jobs: Vec<Vec<Face<26>>> = Vec::new();
    let mut last_origin = None;
    let mut pending = 0;
    let build = |jobs| {
        workers.map(jobs, |_, mut faces: Vec<Face<26>>| {
            let mut words = Vec::with_capacity(8 + 34 * faces.len());
            words.resize(8, 0);
            emit(&mut words, &mut faces, None, None);
            words
        })
    };
    let mut glass = Vec::new();
    let mut order = 0u32;
    let result = source
        .try_stream_supplement(|pages| {
            for page in pages {
                // Stream batches can end inside a page. Splitting one dense
                // page into overlapping subtrees makes rays visit every batch.
                if last_origin != Some(page.origin) {
                    last_origin = Some(page.origin);
                    jobs.push(Vec::with_capacity(page.quads.len()));
                }
                let opaque = jobs.last_mut().unwrap();
                let before = opaque.len();
                let offset = super::super::super::instance::page_offset(page.origin, origin);
                for q in &page.quads {
                    if source.textures.entity_texture_pass(q.texture).is_some() {
                        return ControlFlow::Break(RenderError::unavailable(
                            "dragon texture passes require special depth and blending",
                        ));
                    }
                    if (data.len() as u64 + 3 + 34 * (u64::from(order) + 1)) * 4 > budget {
                        return ControlFlow::Break(RenderError::unavailable(
                            "supplemental BVH exceeds navigation buffer budget",
                        ));
                    }
                    let mut p = page.quad_positions(q);
                    let mut normal = page.quad_normal(q);
                    let mut base = offset;
                    let mut mode = 0;
                    if q.billboard != BillboardMode::None {
                        let pivot = if let Some(model) = q.model_billboard(&page) {
                            mode = 1;
                            normal = model.normal;
                            p = model.offsets;
                            model.pivot
                        } else {
                            mode = match q.billboard {
                                BillboardMode::Vertical => 2,
                                BillboardMode::Horizontal => 3,
                                _ => 1,
                            };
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
                    let mut words = [0; 26];
                    words[..3].copy_from_slice(&base.map(f32::to_bits));
                    for (i, v) in p.iter().enumerate() {
                        words[3 + i * 3..6 + i * 3].copy_from_slice(&v.map(f32::to_bits));
                    }
                    words[15..18].copy_from_slice(&normal.map(f32::to_bits));
                    for (i, [u, v]) in q.uvs.into_iter().enumerate() {
                        words[18 + i] = u as u16 as u32 | ((v as u16 as u32) << 16);
                    }
                    words[22] = u32::from_le_bytes(q.color);
                    let lit = options.lighting == crate::LightingProfile::SimpleAoV1;
                    words[23] = u32::from(q.texture)
                        | (q.layer.index() as u32) << 16
                        | mode << 18
                        | u32::from(lit && q.shade) << 20;
                    words[24] = u32::from_le_bytes(if lit { q.ao } else { [3; 4] });
                    if mode == 0 && q.layer == RenderLayer::Translucent {
                        words[23] |= rectangle(p, normal);
                    }
                    if (0..3).any(|a| hi[a] - lo[a] > 1.) {
                        words[23] |= 1 << 28;
                    }
                    words[25] = order;
                    order += 1;
                    let tree = if q.layer == RenderLayer::Translucent {
                        &mut glass
                    } else {
                        &mut *opaque
                    };
                    tree.push(Face { lo, hi, words });
                }
                pending += opaque.len() - before;
                if opaque.is_empty() {
                    jobs.pop();
                    last_origin = None;
                } else if pending >= 262144 {
                    // Bound scratch space while preserving the mesh page order.
                    trees.extend(build(std::mem::take(&mut jobs)));
                    pending = 0;
                    last_origin = None;
                }
            }
            ControlFlow::Continue(())
        })
        .map_err(|e| RenderError::invalid(e.to_string()))?;
    if let ControlFlow::Break(e) = result {
        return Err(e);
    }
    // The first offset row is reserved. Entry planes occupy its first 45 words.
    data[header] = data.len() as u32 - 8;
    trees.extend(build(jobs));
    let deep = glass.len() >= 1024 || order as usize - glass.len() >= 65536;
    let mut roots: Vec<_> = trees
        .iter()
        .enumerate()
        .map(|(i, page)| Face {
            lo: std::array::from_fn(|a| f32::from_bits(page[8 + a])),
            hi: std::array::from_fn(|a| f32::from_bits(page[11 + a])),
            words: [i as u32],
        })
        .collect();
    data.reserve(trees.iter().map(Vec::len).sum());
    emit_tree(data, &mut roots, None, None, &trees);
    data[header + 1] = data.len() as u32 - 8;
    // The last four words of the reserved row follow the ray intercept.
    let axis = emit(data, &mut glass, deep.then_some(u32::MAX), None);
    if deep {
        data[header + 16] = 1 + axis;
    }
    data[header + 2] = data.len() as u32 - 8;
    Ok(())
}

// A leaf references a shared run of quads plus a translation and the
// original submission order. Split mixed models into opaque and glass runs.
fn instances<'a>(
    data: &mut Vec<u32>,
    header: usize,
    items: impl Iterator<Item = ([f64; 3], &'a [blockscope_entity_mesh::EntityQuad])>,
    origin: [i32; 3],
    options: &RenderOptions,
    budget: u64,
) -> Result<(), RenderError> {
    use std::collections::HashMap;
    let mut models = HashMap::new();
    let mut trees = [Vec::new(), Vec::new()];
    let mut order = 0u32;
    let limit = budget.min(1 << 30) / 4;
    for (pos, quads) in items {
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
        let [x, y, z] = base.map(f32::to_bits);
        for (tree, run) in trees.iter_mut().zip(runs.iter()) {
            if let Some((ptr, lo, hi)) = run {
                tree.push(Face {
                    lo: std::array::from_fn(|a| base[a] + lo[a]),
                    hi: std::array::from_fn(|a| base[a] + hi[a]),
                    words: [x, y, z, *ptr, order],
                });
            }
        }
        order = order.saturating_add(quads.len() as u32);
        if order > 0x3fff_ffff
            || data.len() as u64 + 25 * (trees[0].len() + trees[1].len()) as u64 > limit
        {
            return Err(RenderError::unavailable(
                "display instances exceed navigation buffer budget",
            ));
        }
    }
    data[header] = data.len() as u32 - 8;
    emit(data, &mut trees[0], None, None);
    data[header + 1] = data.len() as u32 - 8;
    let axis = emit(data, &mut trees[1], Some(u32::MAX), None);
    data[header + 16] = axis + 1;
    data[header + 18] = 1;
    data[header + 2] = data.len() as u32 - 8;
    Ok(())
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

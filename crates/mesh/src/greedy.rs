//! Conservative greedy merging for page-local quads.
//!
//! Only axis-aligned unit faces with identical material, lighting, and UV
//! mapping are merged. Translucent faces are excluded because their draw order
//! is significant, and non-uniform ambient occlusion is excluded because a
//! larger quad cannot reproduce per-corner variation at the original cell
//! boundaries.

use crate::{MeshError, MeshStatistics, NO_TEXTURE, RenderLayer, UV_SCALE, Vertex};
use std::collections::HashMap;

/// A quad before page packing. Greedy merging works on float vertices and the
/// builder then packs the result into [`crate::Quad`].
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct PendingQuad {
    pub vertices: [Vertex; 4],
    pub normal: [f32; 3],
    pub color: [u8; 4],
    pub ao: [u8; 4],
    pub texture: u16,
    pub layer: RenderLayer,
    pub shade: bool,
}

const PAGE: usize = 16;
const CELLS: usize = PAGE * PAGE;
const NONE: u32 = u32::MAX;
const BLOCKED: u32 = u32::MAX - 1;
const EPSILON: f32 = 1e-4;

/// Textured merges are capped so Q12 UVs stay inside `i16`. One block adds
/// about one UV unit, and seven blocks keep the far corner below 8.
const MAX_TEXTURED_SPAN: usize = 7;

enum Group {
    One {
        cell: u16,
        index: u32,
    },
    Many {
        items: Vec<(u16, u32)>,
        seen: [u64; 4],
    },
    Blocked,
}

struct Entry<T> {
    source: T,
    span: [u8; 2],
}

/// Keep the source location and merge decision, not the expanded vertices.
/// The page grid and model tables stay immutable until packing is complete.
pub(crate) struct GreedyPage<T> {
    entries: Vec<Entry<T>>,
    groups: HashMap<MergeKey, Group>,
    minimum: usize,
}

impl<T> Default for GreedyPage<T> {
    fn default() -> Self {
        Self {
            entries: Vec::new(),
            groups: HashMap::new(),
            minimum: 0,
        }
    }
}

pub(crate) fn allocation_error(_: std::collections::TryReserveError) -> MeshError {
    MeshError::limit("insufficient memory for greedy page geometry")
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct MergeKey {
    axis: u8,
    sign: i8,
    plane: i16,
    texture: u16,
    color: [u8; 4],
    layer: u8,
    shade: bool,
    ao: [u8; 4],
    uvs: [[i16; 2]; 4],
}

struct FaceInfo {
    axis: usize,
    sign: i8,
    plane: i16,
    u: usize,
    v: usize,
}

impl FaceInfo {
    fn cell(&self) -> usize {
        self.v * PAGE + self.u
    }
}

fn tangents(axis: usize) -> (usize, usize) {
    match axis {
        0 => (1, 2),
        1 => (0, 2),
        _ => (0, 1),
    }
}

fn normal_axis(normal: [f32; 3]) -> Option<(usize, i8)> {
    if !normal.iter().all(|value| value.is_finite()) {
        return None;
    }
    let axis = (0..3).max_by(|a, b| normal[*a].abs().total_cmp(&normal[*b].abs()))?;
    if normal.iter().filter(|value| value.abs() > 0.5).count() != 1 {
        return None;
    }
    Some((axis, if normal[axis] > 0.0 { 1 } else { -1 }))
}

fn unit_face(quad: &PendingQuad) -> Option<FaceInfo> {
    let (axis, sign) = normal_axis(quad.normal)?;
    for (index, value) in quad.normal.iter().enumerate() {
        let expected = if index == axis { f32::from(sign) } else { 0.0 };
        if (value - expected).abs() > EPSILON {
            return None;
        }
    }
    let plane = quad.vertices[0].position[axis];
    if quad
        .vertices
        .iter()
        .any(|vertex| (vertex.position[axis] - plane).abs() > EPSILON)
    {
        return None;
    }
    let rounded_plane = plane.round();
    if (rounded_plane - plane).abs() > EPSILON {
        return None;
    }

    let (u_axis, v_axis) = tangents(axis);
    let mut min_u = f32::INFINITY;
    let mut max_u = f32::NEG_INFINITY;
    let mut min_v = f32::INFINITY;
    let mut max_v = f32::NEG_INFINITY;
    for vertex in &quad.vertices {
        min_u = min_u.min(vertex.position[u_axis]);
        max_u = max_u.max(vertex.position[u_axis]);
        min_v = min_v.min(vertex.position[v_axis]);
        max_v = max_v.max(vertex.position[v_axis]);
    }
    if (max_u - min_u - 1.0).abs() > EPSILON || (max_v - min_v - 1.0).abs() > EPSILON {
        return None;
    }

    let u = min_u.round();
    let v = min_v.round();
    if (u - min_u).abs() > EPSILON || (v - min_v).abs() > EPSILON {
        return None;
    }
    if !(0.0..PAGE as f32).contains(&u) || !(0.0..PAGE as f32).contains(&v) {
        return None;
    }
    for vertex in &quad.vertices {
        let du = (vertex.position[u_axis] - u).round();
        let dv = (vertex.position[v_axis] - v).round();
        if !(0.0..=1.0).contains(&du)
            || !(0.0..=1.0).contains(&dv)
            || (vertex.position[u_axis] - u - du).abs() > EPSILON
            || (vertex.position[v_axis] - v - dv).abs() > EPSILON
        {
            return None;
        }
    }

    Some(FaceInfo {
        axis,
        sign,
        plane: rounded_plane as i16,
        u: u as usize,
        v: v as usize,
    })
}

fn merge_candidate(quad: &PendingQuad) -> Option<FaceInfo> {
    if quad.layer == RenderLayer::Translucent || quad.ao != [quad.ao[0]; 4] {
        return None;
    }
    // Repeating a textured unit requires all four UVs to agree modulo a
    // whole period, independent of the template's corner order.
    if quad.texture != NO_TEXTURE {
        let period = UV_SCALE as i32;
        for vertex in &quad.vertices[1..] {
            for (uv, first) in vertex.uv.into_iter().zip(quad.vertices[0].uv) {
                if (i32::from(uv) - i32::from(first)) % period != 0 {
                    return None;
                }
            }
        }
    }
    unit_face(quad)
}

fn layer_index(layer: RenderLayer) -> usize {
    match layer {
        RenderLayer::Opaque => 0,
        RenderLayer::Cutout => 1,
        RenderLayer::Translucent => 2,
    }
}

fn merge_quad(
    template: &PendingQuad,
    u: usize,
    v: usize,
    width: usize,
    height: usize,
) -> Option<PendingQuad> {
    let (axis, _) = normal_axis(template.normal)?;
    let (u_axis, v_axis) = tangents(axis);
    let u0 = u as f32;
    let v0 = v as f32;

    let mut du = [0i32; 4];
    let mut dv = [0i32; 4];
    let mut corners: [Option<[i32; 2]>; 4] = [None; 4];

    for (index, vertex) in template.vertices.iter().enumerate() {
        let local_u = vertex.position[u_axis] - u0;
        let local_v = vertex.position[v_axis] - v0;
        let nu = local_u.round() as i32;
        let nv = local_v.round() as i32;
        if !(0..=1).contains(&nu)
            || !(0..=1).contains(&nv)
            || (local_u - nu as f32).abs() > EPSILON
            || (local_v - nv as f32).abs() > EPSILON
        {
            return None;
        }
        du[index] = nu;
        dv[index] = nv;
        if template.texture != NO_TEXTURE {
            let corner = (nv * 2 + nu) as usize;
            if corners[corner].is_some() {
                return None;
            }
            corners[corner] = Some([i32::from(vertex.uv[0]), i32::from(vertex.uv[1])]);
        }
    }

    let mut merged = template.clone();
    for index in 0..4 {
        let global_u = du[index] * width as i32;
        let global_v = dv[index] * height as i32;
        merged.vertices[index].position[u_axis] = u0 + global_u as f32;
        merged.vertices[index].position[v_axis] = v0 + global_v as f32;
    }

    if template.texture == NO_TEXTURE {
        return Some(merged);
    }

    let uv00 = corners[0]?;
    let uv10 = corners[1]?;
    let uv01 = corners[2]?;
    let uv11 = corners[3]?;
    let delta_u = [uv10[0] - uv00[0], uv10[1] - uv00[1]];
    let delta_v = [uv01[0] - uv00[0], uv01[1] - uv00[1]];
    if uv11
        != [
            uv00[0] + delta_u[0] + delta_v[0],
            uv00[1] + delta_u[1] + delta_v[1],
        ]
    {
        return None;
    }

    for index in 0..4 {
        let global_u = du[index] * width as i32;
        let global_v = dv[index] * height as i32;
        let uv = [
            uv00[0] + global_u * delta_u[0] + global_v * delta_v[0],
            uv00[1] + global_u * delta_u[1] + global_v * delta_v[1],
        ];
        if !(i32::from(i16::MIN)..=i32::from(i16::MAX)).contains(&uv[0])
            || !(i32::from(i16::MIN)..=i32::from(i16::MAX)).contains(&uv[1])
        {
            return None;
        }
        merged.vertices[index].uv = [uv[0] as i16, uv[1] as i16];
    }

    Some(merged)
}

fn valid_index(index: u32, quad_count: usize) -> bool {
    index != NONE && index != BLOCKED && (index as usize) < quad_count
}

fn merge_group<T: Copy>(
    quads: &mut [Entry<T>],
    load: &impl Fn(T) -> PendingQuad,
    cells: &[u32; CELLS],
    removed_by_layer: &mut [u64; 3],
    max_span: usize,
) {
    let quad_count = quads.len();
    let mut visited = [false; CELLS];

    for v in 0..PAGE {
        for u in 0..PAGE {
            let start = v * PAGE + u;
            if visited[start] || !valid_index(cells[start], quad_count) {
                continue;
            }

            let mut width = 1;
            while u + width < PAGE && width < max_span {
                let cell = start + width;
                if visited[cell] || !valid_index(cells[cell], quad_count) {
                    break;
                }
                width += 1;
            }

            let mut height = 1;
            'grow: while v + height < PAGE && height < max_span {
                let row = (v + height) * PAGE + u;
                for offset in 0..width {
                    let cell = row + offset;
                    if visited[cell] || !valid_index(cells[cell], quad_count) {
                        break 'grow;
                    }
                }
                height += 1;
            }

            for row in v..v + height {
                for column in u..u + width {
                    visited[row * PAGE + column] = true;
                }
            }

            if width * height == 1 {
                continue;
            }

            let template_index = cells[start] as usize;
            let template = load(quads[template_index].source);
            if merge_quad(&template, u, v, width, height).is_none() {
                continue;
            }
            let layer = layer_index(template.layer);
            quads[template_index].span = [width as u8, height as u8];

            for row in v..v + height {
                for column in u..u + width {
                    let cell = row * PAGE + column;
                    let index = cells[cell];
                    if index == cells[start] {
                        continue;
                    }
                    if valid_index(index, quad_count) {
                        quads[index as usize].span = [0; 2];
                        removed_by_layer[layer] += 1;
                    }
                }
            }
        }
    }
}

impl MergeKey {
    fn new(quad: &PendingQuad, face: &FaceInfo) -> Self {
        Self {
            axis: face.axis as u8,
            sign: face.sign,
            plane: face.plane,
            texture: quad.texture,
            color: quad.color,
            layer: layer_index(quad.layer) as u8,
            shade: quad.shade,
            ao: quad.ao,
            uvs: if quad.texture == NO_TEXTURE {
                [[0, 0]; 4]
            } else {
                [
                    quad.vertices[0].uv,
                    quad.vertices[1].uv,
                    quad.vertices[2].uv,
                    quad.vertices[3].uv,
                ]
            },
        }
    }
}

impl<T: Copy> GreedyPage<T> {
    pub(crate) fn minimum_quads(&self) -> usize {
        self.minimum
    }

    pub(crate) fn push(
        &mut self,
        source: T,
        quad: &PendingQuad,
        check: impl FnOnce(usize) -> Result<(), MeshError>,
    ) -> Result<(), MeshError> {
        let index = u32::try_from(self.entries.len())
            .ok()
            .filter(|i| *i < BLOCKED)
            .ok_or_else(|| MeshError::limit("greedy page face index overflow"))?;
        // Each group needs at least one output face. Only an unused cell in
        // an existing group can join it for free; duplicates cannot merge.
        let candidate = merge_candidate(quad).map(|face| {
            let key = MergeKey::new(quad, &face);
            (key, face.cell() as u16, self.groups.get_mut(&key))
        });
        let can_join = matches!(&candidate, Some((_, cell, Some(group))) if group.accepts(*cell));
        let minimum = self.minimum + usize::from(!can_join);
        check(minimum)?;
        if self.entries.len() == self.entries.capacity() {
            self.entries
                .try_reserve_exact((self.entries.len() / 4).max(64))
                .map_err(allocation_error)?;
        }
        if let Some((key, cell, group)) = candidate {
            if let Some(group) = group {
                group.insert(cell, index)?;
            } else {
                self.groups.try_reserve(1).map_err(allocation_error)?;
                self.groups.insert(key, Group::One { cell, index });
            }
        }
        self.entries.push(Entry {
            source,
            span: [1; 2],
        });
        self.minimum = minimum;
        Ok(())
    }

    pub(crate) fn merge<F: Fn(T) -> PendingQuad>(
        mut self,
        statistics: &mut MeshStatistics,
        load: F,
    ) -> impl Iterator<Item = PendingQuad> + use<T, F> {
        let mut removed = [0u64; 3];
        for (key, group) in self.groups {
            let Group::Many { items, .. } = group else {
                continue;
            };
            let mut cells = [NONE; CELLS];
            for (cell, index) in items {
                let slot = &mut cells[cell as usize];
                *slot = if *slot == NONE { index } else { BLOCKED };
            }
            let max_span = if key.texture == NO_TEXTURE {
                PAGE
            } else {
                MAX_TEXTURED_SPAN
            };
            merge_group(&mut self.entries, &load, &cells, &mut removed, max_span);
        }
        let total: u64 = removed.iter().sum();
        statistics.quads -= total;
        statistics.vertices -= total * 4;
        statistics.opaque_quads -= removed[0];
        statistics.cutout_quads -= removed[1];
        statistics.translucent_quads -= removed[2];

        self.entries
            .into_iter()
            .filter_map(move |entry| match entry.span {
                [0, 0] => None,
                [1, 1] => Some(load(entry.source)),
                [width, height] => {
                    let quad = load(entry.source);
                    let face = unit_face(&quad).expect("validated merge template");
                    Some(
                        merge_quad(&quad, face.u, face.v, width.into(), height.into())
                            .expect("validated merge span"),
                    )
                }
            })
    }
}

impl Group {
    fn accepts(&self, cell: u16) -> bool {
        match self {
            Self::One { cell: first, .. } => cell != *first,
            Self::Many { seen, .. } => seen[cell as usize / 64] & (1 << (cell % 64)) == 0,
            Self::Blocked => false,
        }
    }

    fn insert(&mut self, cell: u16, index: u32) -> Result<(), MeshError> {
        match self {
            Self::One {
                cell: first,
                index: i,
            } => {
                if *first == cell {
                    *self = Self::Blocked;
                } else {
                    let mut seen = [0; 4];
                    let mut items = Vec::new();
                    items.try_reserve(2).map_err(allocation_error)?;
                    for (c, i) in [(*first, *i), (cell, index)] {
                        seen[c as usize / 64] |= 1 << (c % 64);
                        items.push((c, i));
                    }
                    *self = Self::Many { items, seen };
                }
            }
            Self::Many { items, seen } => {
                seen[cell as usize / 64] |= 1 << (cell % 64);
                items.try_reserve(1).map_err(allocation_error)?;
                items.push((cell, index));
            }
            Self::Blocked => {}
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Vertex, ambient_occlusion_level};

    fn unit_quad(x: usize, y: usize, texture: u16) -> PendingQuad {
        let x = x as f32;
        let y = y as f32;
        let vertices = [
            Vertex {
                position: [x, y, 0.0],
                uv: [0, 0],
            },
            Vertex {
                position: [x + 1.0, y, 0.0],
                uv: [4096, 0],
            },
            Vertex {
                position: [x + 1.0, y + 1.0, 0.0],
                uv: [4096, 4096],
            },
            Vertex {
                position: [x, y + 1.0, 0.0],
                uv: [0, 4096],
            },
        ];
        PendingQuad {
            vertices,
            normal: [0.0, 0.0, -1.0],
            color: [255, 255, 255, 255],
            ao: [3, 3, 3, 3],
            texture,
            layer: RenderLayer::Opaque,
            shade: false,
        }
    }

    fn stats_for(quads: &[PendingQuad]) -> MeshStatistics {
        let mut statistics = MeshStatistics::default();
        for quad in quads {
            statistics.add_quad(quad.layer);
        }
        statistics
    }

    fn merge(quads: &mut Vec<PendingQuad>) -> MeshStatistics {
        let mut statistics = stats_for(quads);
        let mut page = GreedyPage::default();
        for quad in quads.iter() {
            page.push(quad, quad, |_| Ok(())).unwrap();
        }
        *quads = page.merge(&mut statistics, PendingQuad::clone).collect();
        statistics
    }

    #[test]
    fn unmergeable_faces_consume_the_limit_before_storage() {
        let unit = unit_quad(0, 0, NO_TEXTURE);
        let mut small = unit.clone();
        small.vertices[2].position[0] = 0.5;
        let mut glass = unit.clone();
        glass.layer = RenderLayer::Translucent;
        let mut shaded = unit.clone();
        shaded.ao[0] = 0;
        let mut cropped = unit_quad(0, 0, 1);
        cropped.vertices[1].uv[0] /= 2;
        cropped.vertices[2].uv[0] /= 2;
        for first in [small, glass, shaded, cropped, unit.clone()] {
            let mut page = GreedyPage::default();
            let check = |n| {
                if n > 1 {
                    Err(MeshError::limit("full"))
                } else {
                    Ok(())
                }
            };
            page.push(0, &first, check).unwrap();
            let mut next = first.clone();
            if first != unit {
                for v in &mut next.vertices {
                    v.position[0] += 1.0;
                }
            }
            assert_eq!(page.push(1, &next, check), Err(MeshError::limit("full")));
            assert_eq!(page.entries.len(), 1);
        }
    }

    #[test]
    fn merges_adjacent_unit_faces() {
        let mut quads = vec![
            unit_quad(0, 0, 1),
            unit_quad(1, 0, 1),
            unit_quad(0, 1, 1),
            unit_quad(1, 1, 1),
        ];
        let stats = merge(&mut quads);

        assert_eq!(quads.len(), 1);
        assert_eq!(stats.quads, 1);
        assert_eq!(stats.vertices, 4);
        assert_eq!(stats.opaque_quads, 1);
        let merged = &quads[0];
        assert_eq!(merged.vertices[0].position, [0.0, 0.0, 0.0]);
        assert_eq!(merged.vertices[1].position, [2.0, 0.0, 0.0]);
        assert_eq!(merged.vertices[2].position, [2.0, 2.0, 0.0]);
        assert_eq!(merged.vertices[3].position, [0.0, 2.0, 0.0]);
        assert_eq!(merged.vertices[2].uv, [8192, 8192]);
        assert_eq!(ambient_occlusion_level(merged.ao[0]), 1.0);
    }

    #[test]
    fn keeps_faces_with_different_textures() {
        let mut quads = vec![unit_quad(0, 0, 1), unit_quad(1, 0, 2)];
        let stats = merge(&mut quads);
        assert_eq!(quads.len(), 2);
        assert_eq!(stats.quads, 2);
    }

    #[test]
    fn keeps_faces_with_non_uniform_ao() {
        let mut quads = vec![unit_quad(0, 0, 1), unit_quad(1, 0, 1)];
        quads[0].ao = [3, 3, 3, 2];
        let stats = merge(&mut quads);
        assert_eq!(quads.len(), 2);
        assert_eq!(stats.quads, 2);
    }

    #[test]
    fn keeps_translucent_faces() {
        let mut quads = vec![unit_quad(0, 0, 1), unit_quad(1, 0, 1)];
        for quad in &mut quads {
            quad.layer = RenderLayer::Translucent;
        }
        let stats = merge(&mut quads);
        assert_eq!(quads.len(), 2);
        assert_eq!(stats.translucent_quads, 2);
    }

    #[test]
    fn caps_textured_spans_to_keep_q12_uvs_in_range() {
        let mut quads = Vec::new();
        for y in 0..8 {
            for x in 0..8 {
                quads.push(unit_quad(x, y, 1));
            }
        }
        merge(&mut quads);
        assert_eq!(quads.len(), 4);
        assert!(quads.iter().all(|quad| {
            quad.vertices
                .iter()
                .all(|vertex| vertex.uv[0] <= 7 * 4096 && vertex.uv[1] <= 7 * 4096)
        }));
    }

    #[test]
    fn untextured_faces_can_merge_across_the_whole_page() {
        let mut quads = Vec::new();
        for y in 0..8 {
            for x in 0..8 {
                quads.push(unit_quad(x, y, NO_TEXTURE));
            }
        }
        merge(&mut quads);
        assert_eq!(quads.len(), 1);
    }

    #[test]
    fn keeps_faces_with_sub_rect_uvs() {
        let mut quads = vec![unit_quad(0, 0, 1), unit_quad(1, 0, 1)];
        for quad in &mut quads {
            quad.vertices[1].uv = [2048, 0];
            quad.vertices[2].uv = [2048, 4096];
            quad.vertices[3].uv = [0, 4096];
        }
        let stats = merge(&mut quads);
        assert_eq!(quads.len(), 2);
        assert_eq!(stats.quads, 2);
    }

    #[test]
    fn keeps_faces_that_are_not_unit_squares() {
        let mut quads = vec![unit_quad(0, 0, 1), unit_quad(1, 0, 1)];
        quads[1].vertices[2].position[0] = 1.5;
        let stats = merge(&mut quads);
        assert_eq!(quads.len(), 2);
        assert_eq!(stats.quads, 2);
    }

    #[test]
    fn duplicate_quads_do_not_disappear() {
        let mut quads = vec![unit_quad(0, 0, 1), unit_quad(0, 0, 1), unit_quad(1, 0, 1)];
        let stats = merge(&mut quads);
        assert_eq!(quads.len(), 3);
        assert_eq!(stats.quads, 3);
    }
}

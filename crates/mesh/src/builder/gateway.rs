use crate::RenderLayer;
use crate::model::{FaceDirection, ModelQuad};
use crate::page::PaletteBlock;

const FACE_SIZE: f32 = 16.0;
// Pack models can rotate by quarter turns using floating-point sin and cos.
const BOUNDARY_EPSILON: f32 = FACE_SIZE * f32::EPSILON * 2.0;

struct FaceRect {
    u: [f32; 2],
    v: [f32; 2],
}

pub(super) fn face_covered(neighbor: &PaletteBlock, face: FaceDirection) -> bool {
    if !neighbor.block.known || neighbor.is_end_gateway {
        return false;
    }

    let mut rects = Vec::new();
    for quad in &neighbor.block.model.quads {
        if quad.face != face || quad.layer.unwrap_or(neighbor.block.layer) != RenderLayer::Opaque {
            continue;
        }
        let Some(rect) = boundary_rect(quad) else {
            continue;
        };
        if rect.u == [0.0, FACE_SIZE] && rect.v == [0.0, FACE_SIZE] {
            return true;
        }
        rects.push(rect);
    }
    if rects.len() < 2 {
        return false;
    }

    // Coverage along V can change only at the U edges of the rectangles.
    let mut edges = vec![0.0];
    edges.extend(rects.iter().flat_map(|rect| rect.u));
    edges.sort_unstable_by(f32::total_cmp);
    edges.dedup();
    rects.sort_unstable_by(|a, b| a.v[0].total_cmp(&b.v[0]));

    edges.into_iter().take_while(|&u| u < FACE_SIZE).all(|u| {
        let mut covered_until = 0.0f32;
        for rect in &rects {
            if rect.v[0] > covered_until {
                break;
            }
            if rect.u[0] <= u && u < rect.u[1] {
                covered_until = covered_until.max(rect.v[1]);
            }
            if covered_until == FACE_SIZE {
                return true;
            }
        }
        false
    })
}

fn boundary_rect(quad: &ModelQuad) -> Option<FaceRect> {
    let (u, v) = quad.face.tangents();
    let axis = 3 - u - v;
    let boundary = if quad.face.normal()[axis] > 0.0 {
        FACE_SIZE
    } else {
        0.0
    };
    if !quad
        .vertices
        .iter()
        .all(|p| (p[axis] - boundary).abs() <= BOUNDARY_EPSILON)
    {
        return None;
    }

    let span = |axis| {
        let coordinates = quad.vertices.map(|p| p[axis]);
        [
            coordinates.into_iter().fold(f32::INFINITY, f32::min),
            coordinates.into_iter().fold(f32::NEG_INFINITY, f32::max),
        ]
    };
    let [u0, u1] = span(u);
    let [v0, v1] = span(v);
    if ![[u0, v0], [u0, v1], [u1, v0], [u1, v1]]
        .iter()
        .all(|&corner| quad.vertices.iter().any(|p| [p[u], p[v]] == corner))
    {
        return None;
    }
    let u = [u0, u1].map(clip_to_boundary);
    let v = [v0, v1].map(clip_to_boundary);
    (u[0] < u[1] && v[0] < v[1]).then_some(FaceRect { u, v })
}

fn clip_to_boundary(value: f32) -> f32 {
    if value <= BOUNDARY_EPSILON {
        0.0
    } else if value >= FACE_SIZE - BOUNDARY_EPSILON {
        FACE_SIZE
    } else {
        value
    }
}

use crate::quad::EntityQuad;
use blockscope_entity::ModelBox;
use blockscope_material::Texture;
use blockscope_mesh::{FaceDirection, RenderLayer, Rgba};

#[derive(Debug, Clone, Copy)]
pub struct BoxSurface {
    pub texture: u16,
    pub color: Rgba,
    pub layer: RenderLayer,
}

/// Build nondegenerate faces of a model box using vanilla's box-unwrap UV layout.
pub fn box_quads(
    model_box: &ModelBox,
    texture_size: [u32; 2],
    surface: BoxSurface,
) -> Vec<EntityQuad> {
    let inflate = f64::from(model_box.inflate);
    let from = [
        f64::from(model_box.from[0]) - inflate,
        f64::from(model_box.from[1]) - inflate,
        f64::from(model_box.from[2]) - inflate,
    ];
    let to = [
        f64::from(model_box.to[0]) + inflate,
        f64::from(model_box.to[1]) + inflate,
        f64::from(model_box.to[2]) + inflate,
    ];
    // Vanilla unfolds UVs from the original size; deformation only moves vertices.
    let width = f64::from(model_box.to[0]) - f64::from(model_box.from[0]);
    let height = f64::from(model_box.to[1]) - f64::from(model_box.from[1]);
    let depth = f64::from(model_box.to[2]) - f64::from(model_box.from[2]);
    if [width, height, depth].iter().any(|size| *size < 0.0)
        || (0..3)
            .any(|axis| !from[axis].is_finite() || !to[axis].is_finite() || to[axis] < from[axis])
    {
        return Vec::new();
    }

    let texture_width = f64::from(texture_size[0].max(1));
    let texture_height = f64::from(texture_size[1].max(1));
    let u = f64::from(model_box.uv[0]);
    let v = f64::from(model_box.uv[1]);

    let mut quads = Vec::with_capacity(6);
    for face in FaceDirection::ALL {
        // A plane keeps both opposing faces for backface culling, not the four
        // zero-area edges. Lines and points consequently produce no quads.
        let axes = match face {
            FaceDirection::Down | FaceDirection::Up => [0, 2],
            FaceDirection::North | FaceDirection::South => [0, 1],
            FaceDirection::West | FaceDirection::East => [1, 2],
        };
        if axes.iter().any(|&axis| to[axis] == from[axis]) {
            continue;
        }
        let vertices = face_vertices(face, from, to);
        let rect = face_rect(face, u, v, depth, width, height);
        let mut uv = [[0.0f32; 2]; 4];
        for (index, vertex) in vertices.iter().enumerate() {
            let mut nu = face_u(face, *vertex, from, to);
            let nv = face_v(face, *vertex, from, to);
            if model_box.mirror {
                nu = 1.0 - nu;
            }
            uv[index] = [
                ((rect[0] + nu * (rect[2] - rect[0])) / texture_width) as f32,
                ((rect[1] + nv * (rect[3] - rect[1])) / texture_height) as f32,
            ];
        }
        quads.push(EntityQuad::new(
            vertices,
            face.normal().map(f64::from),
            uv,
            surface.texture,
            surface.color,
            surface.layer,
            true,
        ));
    }
    quads
}

fn face_vertices(face: FaceDirection, from: [f64; 3], to: [f64; 3]) -> [[f64; 3]; 4] {
    let [x1, y1, z1] = from;
    let [x2, y2, z2] = to;
    match face {
        FaceDirection::Down => [[x1, y1, z2], [x1, y1, z1], [x2, y1, z1], [x2, y1, z2]],
        FaceDirection::Up => [[x1, y2, z1], [x1, y2, z2], [x2, y2, z2], [x2, y2, z1]],
        FaceDirection::North => [[x1, y1, z1], [x1, y2, z1], [x2, y2, z1], [x2, y1, z1]],
        FaceDirection::South => [[x2, y1, z2], [x2, y2, z2], [x1, y2, z2], [x1, y1, z2]],
        FaceDirection::West => [[x1, y1, z2], [x1, y2, z2], [x1, y2, z1], [x1, y1, z1]],
        FaceDirection::East => [[x2, y1, z1], [x2, y2, z1], [x2, y2, z2], [x2, y1, z2]],
    }
}

/// UV rectangle in texture pixels: `[u0, v0, u1, v1]`.
fn face_rect(face: FaceDirection, u: f64, v: f64, depth: f64, width: f64, height: f64) -> [f64; 4] {
    match face {
        // Model geometry has already changed from vanilla Y-down to Y-up.
        FaceDirection::Up => [u + depth, v, u + depth + width, v + depth],
        FaceDirection::Down => [u + depth + width, v, u + depth + width + width, v + depth],
        FaceDirection::West => [u, v + depth, u + depth, v + depth + height],
        FaceDirection::North => [u + depth, v + depth, u + depth + width, v + depth + height],
        FaceDirection::East => [
            u + depth + width,
            v + depth,
            u + depth + width + depth,
            v + depth + height,
        ],
        FaceDirection::South => [
            u + depth + width + depth,
            v + depth,
            u + depth + width + depth + width,
            v + depth + height,
        ],
    }
}

fn face_u(face: FaceDirection, vertex: [f64; 3], from: [f64; 3], to: [f64; 3]) -> f64 {
    match face {
        FaceDirection::Down | FaceDirection::Up => (vertex[0] - from[0]) / (to[0] - from[0]),
        FaceDirection::North => (to[0] - vertex[0]) / (to[0] - from[0]),
        FaceDirection::South => (vertex[0] - from[0]) / (to[0] - from[0]),
        FaceDirection::West => (to[2] - vertex[2]) / (to[2] - from[2]),
        FaceDirection::East => (vertex[2] - from[2]) / (to[2] - from[2]),
    }
}

fn face_v(face: FaceDirection, vertex: [f64; 3], from: [f64; 3], to: [f64; 3]) -> f64 {
    match face {
        // Vanilla's down and up polygons both run v from the max-Z edge at the
        // top of the rect to the min-Z edge at the bottom.
        FaceDirection::Down | FaceDirection::Up => (to[2] - vertex[2]) / (to[2] - from[2]),
        FaceDirection::North | FaceDirection::South | FaceDirection::West | FaceDirection::East => {
            (to[1] - vertex[1]) / (to[1] - from[1])
        }
    }
}

/// Classify a decoded texture into the render layer its alpha needs.
pub fn texture_layer(texture: &Texture) -> RenderLayer {
    let mut cutout = false;
    let mut translucent = false;
    for pixel in texture.rgba.as_chunks::<4>().0 {
        let alpha = pixel[3];
        cutout |= alpha == 0;
        translucent |= alpha > 0 && alpha < 255;
    }
    if translucent {
        RenderLayer::Translucent
    } else if cutout {
        RenderLayer::Cutout
    } else {
        RenderLayer::Opaque
    }
}

#[cfg(test)]
mod tests {
    use super::{BoxSurface, box_quads, texture_layer};
    use blockscope_entity::ModelBox;
    use blockscope_material::Texture;
    use blockscope_mesh::{FaceDirection, RenderLayer, Rgba};

    fn surface() -> BoxSurface {
        BoxSurface {
            texture: 3,
            color: Rgba::WHITE,
            layer: RenderLayer::Opaque,
        }
    }

    fn model_box(mirror: bool) -> ModelBox {
        ModelBox {
            from: [0.0, 0.0, 0.0],
            to: [2.0, 4.0, 6.0],
            uv: [0.0, 0.0],
            texture: 0,
            inflate: 0.0,
            mirror,
            layer: None,
            visible_when: None,
        }
    }

    #[test]
    fn emits_six_faces_with_the_box_unwrap_rects() {
        let quads = box_quads(&model_box(false), [64, 64], surface());
        assert_eq!(quads.len(), 6);

        let up = quads
            .iter()
            .find(|quad| quad.normal == [0.0, 1.0, 0.0])
            .unwrap();
        assert_eq!(up.positions[0], [0.0, 4.0, 0.0]);
        // The normalized top retains the raw DOWN polygon's UVs: minZ
        // samples the bottom of the rectangle, maxZ the top.
        assert_eq!(up.uv[0], [6.0 / 64.0, 6.0 / 64.0]);
        assert_eq!(up.uv[1], [6.0 / 64.0, 0.0]);
        assert_eq!(up.uv[2], [8.0 / 64.0, 0.0]);

        let north = quads
            .iter()
            .find(|quad| quad.normal == [0.0, 0.0, -1.0])
            .unwrap();
        assert_eq!(north.uv[0], [8.0 / 64.0, 10.0 / 64.0]);
        assert_eq!(north.uv[1], [8.0 / 64.0, 6.0 / 64.0]);
        assert_eq!(north.uv[2], [6.0 / 64.0, 6.0 / 64.0]);
        assert_eq!(north.uv[3], [6.0 / 64.0, 10.0 / 64.0]);

        let south = quads
            .iter()
            .find(|quad| quad.normal == [0.0, 0.0, 1.0])
            .unwrap();
        assert_eq!(south.uv[0], [16.0 / 64.0, 10.0 / 64.0]);
        assert_eq!(south.uv[2], [14.0 / 64.0, 6.0 / 64.0]);
    }

    #[test]
    fn y_up_caps_match_original_model_part_vertex_uvs() {
        // Raw Cube(0,0,0, 2,4,6), normalized by y -> 4-y. Vanilla DOWN
        // becomes our top, UP becomes our bottom. Keep UVs on those vertices.
        for mirror in [false, true] {
            let quads = box_quads(&model_box(mirror), [64, 64], surface());
            for (normal, corners) in [
                (
                    [0.0, 1.0, 0.0],
                    [
                        ([2.0, 4.0, 6.0], [8.0, 0.0]),
                        ([0.0, 4.0, 6.0], [6.0, 0.0]),
                        ([0.0, 4.0, 0.0], [6.0, 6.0]),
                        ([2.0, 4.0, 0.0], [8.0, 6.0]),
                    ],
                ),
                (
                    [0.0, -1.0, 0.0],
                    [
                        ([2.0, 0.0, 0.0], [10.0, 6.0]),
                        ([0.0, 0.0, 0.0], [8.0, 6.0]),
                        ([0.0, 0.0, 6.0], [8.0, 0.0]),
                        ([2.0, 0.0, 6.0], [10.0, 0.0]),
                    ],
                ),
            ] {
                let quad = quads.iter().find(|q| q.normal == normal).unwrap();
                for (mut position, uv) in corners {
                    if mirror {
                        position[0] = 2.0 - position[0];
                    }
                    let index = quad.positions.iter().position(|p| *p == position).unwrap();
                    assert_eq!(
                        quad.uv[index],
                        uv.map(|v| v / 64.0),
                        "{normal:?} {position:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn mirror_flips_u_within_each_face() {
        let plain = box_quads(&model_box(false), [64, 64], surface());
        let mirrored = box_quads(&model_box(true), [64, 64], surface());
        for (plain, mirrored) in plain.iter().zip(&mirrored) {
            let left = plain
                .uv
                .iter()
                .map(|uv| f64::from(uv[0]) * 64.0)
                .fold(f64::INFINITY, f64::min);
            let right = plain
                .uv
                .iter()
                .map(|uv| f64::from(uv[0]) * 64.0)
                .fold(f64::NEG_INFINITY, f64::max);
            for index in 0..4 {
                let plain_u = f64::from(plain.uv[index][0]) * 64.0;
                let mirrored_u = f64::from(mirrored.uv[index][0]) * 64.0;
                assert!((plain_u + mirrored_u - left - right).abs() < 1e-4);
            }
        }
    }

    #[test]
    fn inflate_expands_all_sides() {
        let mut inflated = model_box(false);
        inflated.inflate = 0.5;
        let quads = box_quads(&inflated, [64, 64], surface());
        let down = quads
            .iter()
            .find(|quad| quad.normal == [0.0, -1.0, 0.0])
            .unwrap();
        assert_eq!(down.positions[0], [-0.5, -0.5, 6.5]);
        let up = quads
            .iter()
            .find(|quad| quad.normal == [0.0, 1.0, 0.0])
            .unwrap();
        assert_eq!(up.positions[0], [-0.5, 4.5, -0.5]);
    }

    #[test]
    fn layers_follow_texture_alpha() {
        let opaque = Texture {
            width: 1,
            height: 1,
            rgba: vec![255, 255, 255, 255],
        };
        let cutout = Texture {
            width: 2,
            height: 1,
            rgba: vec![255, 255, 255, 255, 0, 0, 0, 0],
        };
        let translucent = Texture {
            width: 2,
            height: 1,
            rgba: vec![255, 255, 255, 255, 0, 0, 0, 64],
        };
        assert_eq!(texture_layer(&opaque), RenderLayer::Opaque);
        assert_eq!(texture_layer(&cutout), RenderLayer::Cutout);
        assert_eq!(texture_layer(&translucent), RenderLayer::Translucent);
    }

    #[test]
    fn negative_inflate_shrinks_all_sides() {
        let mut shrunk = model_box(false);
        shrunk.inflate = -0.5;
        let quads = box_quads(&shrunk, [64, 64], surface());
        let down = quads
            .iter()
            .find(|quad| quad.normal == [0.0, -1.0, 0.0])
            .unwrap();
        assert_eq!(down.positions[0], [0.5, 0.5, 5.5]);
        let up = quads
            .iter()
            .find(|quad| quad.normal == [0.0, 1.0, 0.0])
            .unwrap();
        assert_eq!(up.positions[0], [0.5, 3.5, 0.5]);
    }

    #[test]
    fn degenerate_boxes_are_empty() {
        let mut invalid = model_box(false);
        invalid.to = invalid.from;
        assert!(box_quads(&invalid, [64, 64], surface()).is_empty());
        assert_eq!(FaceDirection::ALL.len(), 6);
    }
}

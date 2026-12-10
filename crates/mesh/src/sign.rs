use crate::{BlockModel, ModelQuad, full_cube_model};
use blockscope_scene::BlockStateKey;

/// Shared regular-sign renderer basis, in 0..16 block-model units.
#[derive(Debug, Clone, Copy)]
pub struct SignGeometry {
    pub wall: bool,
    rotation: f32,
}

/// Original sign model pixels; the atlas is 64x32.
pub struct SignPart {
    pub from: [f32; 3],
    pub to: [f32; 3],
    pub uv: [f32; 2],
}

impl SignGeometry {
    pub fn from_state(state: &BlockStateKey) -> Option<Self> {
        let name = state.name.strip_prefix("minecraft:").unwrap_or(&state.name);
        if !name.ends_with("_sign") || name.ends_with("_hanging_sign") {
            return None;
        }
        let wall = name.ends_with("_wall_sign");
        let yaw = if wall {
            match state
                .properties
                .get("facing")
                .map(String::as_str)
                .unwrap_or("north")
            {
                "south" => 0.0,
                "west" => 90.0,
                "north" => 180.0,
                "east" => 270.0,
                _ => 180.0,
            }
        } else {
            state
                .properties
                .get("rotation")
                .and_then(|v| v.parse::<u8>().ok())
                .unwrap_or(0) as f32
                * 22.5
        };
        Some(Self {
            wall,
            rotation: -yaw,
        })
    }

    pub fn parts(&self) -> impl Iterator<Item = SignPart> {
        [
            SignPart {
                from: [-12.0, -14.0, -1.0],
                to: [12.0, -2.0, 1.0],
                uv: [0.0, 0.0],
            },
            SignPart {
                from: [-1.0, -2.0, -1.0],
                to: [1.0, 12.0, 1.0],
                uv: [0.0, 14.0],
            },
        ]
        .into_iter()
        .take(if self.wall { 1 } else { 2 })
    }

    /// Transform upright offsets around the renderer origin at the block center.
    pub fn transform_point(&self, mut p: [f32; 3]) -> [f32; 3] {
        if self.wall {
            p[1] -= 5.0;
            p[2] -= 7.0;
        }
        let [x, y, z] = self.rotate(p);
        [8.0 + x, 8.0 + y, 8.0 + z]
    }

    pub fn model_point(&self, p: [f32; 3]) -> [f32; 3] {
        self.transform_point([p[0] * 2.0 / 3.0, -p[1] * 2.0 / 3.0, -p[2] * 2.0 / 3.0])
    }

    pub fn model_normal(&self, n: [f32; 3]) -> [f32; 3] {
        self.rotate([n[0], -n[1], -n[2]])
    }

    fn rotate(&self, p: [f32; 3]) -> [f32; 3] {
        let (s, c) = self.rotation.to_radians().sin_cos();
        [c * p[0] + s * p[2], p[1], -s * p[0] + c * p[2]]
    }

    pub fn model(&self) -> BlockModel {
        let mut quads = Vec::new();
        for part in self.parts() {
            for quad in &full_cube_model().quads {
                let mut q: ModelQuad = quad.clone();
                q.vertices = q.vertices.map(|p| {
                    self.model_point(std::array::from_fn(|a| {
                        part.from[a] + p[a] / 16.0 * (part.to[a] - part.from[a])
                    }))
                });
                q.normal = self.model_normal(q.normal);
                q.cullface = None;
                quads.push(q);
            }
        }
        BlockModel {
            quads,
            is_full_cube: false,
            ambient_occlusion: false,
        }
    }
}

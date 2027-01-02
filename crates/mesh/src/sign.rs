use crate::{BlockModel, ModelQuad, full_cube_model};
use blockscope_scene::BlockStateKey;

/// Shared regular-sign renderer basis, in 0..16 block-model units.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SignGeometry {
    pub wall: bool,
    pub hanging: bool,
    attached: bool,
    rotation: f32,
    sin_cos: (f32, f32),
}

/// Original sign model pixels; the atlas is 64x32.
pub struct SignPart {
    pub from: [f32; 3],
    pub to: [f32; 3],
    pub uv: [f32; 2],
}

impl SignGeometry {
    pub fn from_state(state: &BlockStateKey) -> Option<Self> {
        let name = match state.name.split_once(':') {
            Some(("minecraft", name)) => name,
            Some(_) => return None,
            None => &state.name,
        };
        let hanging = name.ends_with("_hanging_sign");
        let wall = name.ends_with("_wall_sign") || name.ends_with("_wall_hanging_sign");
        let suffix = match (wall, hanging) {
            (true, true) => "_wall_hanging_sign",
            (false, true) => "_hanging_sign",
            (true, false) => "_wall_sign",
            (false, false) => "_sign",
        };
        let wood = name.strip_suffix(suffix)?;
        if ![
            "oak", "spruce", "birch", "jungle", "acacia", "dark_oak", "mangrove", "cherry",
            "pale_oak", "poplar", "bamboo", "crimson", "warped",
        ]
        .contains(&wood)
        {
            return None;
        }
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
            hanging,
            attached: state
                .properties
                .get("attached")
                .is_some_and(|v| v == "true"),
            rotation: -yaw,
            sin_cos: (-yaw).to_radians().sin_cos(),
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
    #[inline]
    pub fn transform_point(&self, mut p: [f32; 3]) -> [f32; 3] {
        if self.wall && !self.hanging {
            p[1] -= 5.0;
            p[2] -= 7.0;
        }
        let [x, y, z] = self.rotate(p);
        [
            8.0 + x,
            if self.hanging { 10.0 + y } else { 8.0 + y },
            8.0 + z,
        ]
    }

    pub fn model_point(&self, p: [f32; 3]) -> [f32; 3] {
        let scale = if self.hanging { 1.0 } else { 2.0 / 3.0 };
        self.transform_point([p[0] * scale, -p[1] * scale, -p[2] * scale])
    }

    pub fn model_normal(&self, n: [f32; 3]) -> [f32; 3] {
        self.rotate([n[0], -n[1], -n[2]])
    }

    #[inline]
    fn rotate(&self, p: [f32; 3]) -> [f32; 3] {
        let (s, c) = self.sin_cos;
        [c * p[0] + s * p[2], p[1], -s * p[0] + c * p[2]]
    }

    /// Legacy hanging-sign 64x32 atlas, including crossed planar chains.
    /// Modern packs provide the block-model equivalents themselves.
    pub fn hanging_model(&self, texture: u16) -> BlockModel {
        use crate::block_entity::primitive::{Matrix, add_cube, cube, model};
        let mut output = model();
        let root = Matrix::scale([1.0, 1.0, -1.0])
            .then(Matrix::rotate([0.0, self.rotation, 0.0]))
            .then(Matrix::translate([8.0, 10.0, 8.0]));
        add_cube(
            &mut output,
            cube([-7.0, -10.0, -1.0], [7.0, 0.0, 1.0], [0.0, 12.0]),
            [64.0, 32.0],
            texture,
            root,
        );
        if self.wall {
            add_cube(
                &mut output,
                cube([-8.0, 4.0, -2.0], [8.0, 6.0, 2.0], [0.0, 0.0]),
                [64.0, 32.0],
                texture,
                root,
            );
        }
        let chains = output.quads.len();
        if self.attached && !self.wall {
            add_cube(
                &mut output,
                cube([-6.0, 0.0, 0.0], [6.0, 6.0, 0.0], [14.0, 6.0]),
                [64.0, 32.0],
                texture,
                root,
            );
        } else {
            for x in [-5.0, 5.0] {
                for (angle, u) in [(-45.0, 0.0), (45.0, 6.0)] {
                    let matrix = Matrix::rotate([0.0, angle, 0.0])
                        .then(Matrix::translate([x, 6.0, 0.0]))
                        .then(root);
                    add_cube(
                        &mut output,
                        cube([-1.5, -6.0, 0.0], [1.5, 0.0, 0.0], [u, 6.0]),
                        [64.0, 32.0],
                        texture,
                        matrix,
                    );
                }
            }
        }
        // Each zero-depth cube emits opposite windings. The sign atlas has
        // only one chain sprite; the usual cube back rectangle is empty.
        for [front, back] in output.quads[chains..].as_chunks_mut::<2>().0 {
            back.uv = front.uv;
            back.uv.reverse();
        }
        output
    }

    pub fn model(&self) -> BlockModel {
        if self.hanging {
            return self.hanging_model(crate::NO_TEXTURE);
        }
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

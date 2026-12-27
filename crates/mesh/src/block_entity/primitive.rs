use crate::{BlockModel, FaceDirection, ModelQuad, Rgba};

#[derive(Clone, Copy)]
pub struct Cube {
    pub from: [f32; 3],
    pub to: [f32; 3],
    pub uv: [f32; 2],
    pub inflate: f32,
    pub mirror: bool,
}

pub(super) struct Part {
    pub name: &'static str,
    pub pivot: [f32; 3],
    pub rotation: [f32; 3],
    pub scale: [f32; 3],
    pub cubes: &'static [Cube],
    pub children: &'static [Part],
}

#[derive(Clone, Copy)]
pub(crate) struct Matrix(pub [[f32; 4]; 4]);

impl Matrix {
    pub const IDENTITY: Self = Self([
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ]);

    pub fn translate(p: [f32; 3]) -> Self {
        let mut matrix = Self::IDENTITY;
        for (axis, value) in p.into_iter().enumerate() {
            matrix.0[axis][3] = value;
        }
        matrix
    }

    pub fn scale(p: [f32; 3]) -> Self {
        let mut matrix = Self::IDENTITY;
        for (axis, value) in p.into_iter().enumerate() {
            matrix.0[axis][axis] = value;
        }
        matrix
    }

    pub fn rotate(angles: [f32; 3]) -> Self {
        let mut matrix = Self::IDENTITY;
        for (axis, degrees) in angles.into_iter().enumerate() {
            if degrees == 0.0 {
                continue;
            }
            // Baked radians-to-degrees conversion leaves tiny error around
            // exact quarter turns; preserve exact block boundaries and seams.
            let turns = degrees / 90.0;
            let (s, c) = if (turns - turns.round()).abs() < 0.000001 {
                match (turns.round() as i32).rem_euclid(4) {
                    0 => (0.0, 1.0),
                    1 => (1.0, 0.0),
                    2 => (0.0, -1.0),
                    _ => (-1.0, 0.0),
                }
            } else {
                degrees.to_radians().sin_cos()
            };
            let mut rotation = Self::IDENTITY;
            let (a, b) = match axis {
                0 => (1, 2),
                1 => (2, 0),
                _ => (0, 1),
            };
            rotation.0[a][a] = c;
            rotation.0[b][b] = c;
            rotation.0[a][b] = -s;
            rotation.0[b][a] = s;
            matrix = matrix.then(rotation);
        }
        matrix
    }

    /// Apply self, then next (column-vector affine convention).
    pub fn then(self, next: Self) -> Self {
        Self(std::array::from_fn(|r| {
            std::array::from_fn(|c| (0..4).map(|k| next.0[r][k] * self.0[k][c]).sum())
        }))
    }

    pub fn point(self, p: [f32; 3]) -> [f32; 3] {
        std::array::from_fn(|r| self.0[r][3] + (0..3).map(|c| self.0[r][c] * p[c]).sum::<f32>())
    }

    fn mirrored(self) -> bool {
        let m = self.0;
        m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1])
            - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0])
            + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0])
            < 0.0
    }
}

pub(crate) fn model() -> BlockModel {
    BlockModel {
        quads: Vec::new(),
        is_full_cube: false,
        ambient_occlusion: false,
    }
}

pub(crate) fn transform(model: &mut BlockModel, matrix: Matrix) {
    let mirrored = matrix.mirrored();
    for quad in &mut model.quads {
        quad.vertices = quad.vertices.map(|p| matrix.point(p));
        if mirrored {
            quad.vertices.reverse();
            quad.uv.reverse();
        }
        quad.normal = normal(quad.vertices);
        quad.face = nearest_face(quad.normal);
        quad.cullface = None;
    }
}

pub(super) fn parts(
    output: &mut BlockModel,
    parts: &[Part],
    atlas: [f32; 2],
    texture: u16,
    root: Matrix,
    pose: &impl Fn(&Part) -> ([f32; 3], [f32; 3]),
) {
    parts_with_faces(
        output,
        parts,
        atlas,
        texture,
        root,
        pose,
        &FaceDirection::ALL,
    );
}

pub(super) fn parts_with_faces(
    output: &mut BlockModel,
    parts: &[Part],
    atlas: [f32; 2],
    texture: u16,
    root: Matrix,
    pose: &impl Fn(&Part) -> ([f32; 3], [f32; 3]),
    faces: &[FaceDirection],
) {
    fn visit(
        output: &mut BlockModel,
        part: &Part,
        parent: ([f32; 3], Matrix),
        atlas: [f32; 2],
        texture: u16,
        pose: &impl Fn(&Part) -> ([f32; 3], [f32; 3]),
        faces: &[FaceDirection],
    ) {
        let (parent_pivot, parent) = parent;
        let (rotation, offset) = pose(part);
        let local = Matrix::scale(part.scale)
            .then(Matrix::rotate(rotation))
            .then(Matrix::translate(std::array::from_fn(|a| {
                part.pivot[a] - parent_pivot[a] + offset[a]
            })))
            .then(parent);
        let matrix = Matrix::translate(part.pivot.map(|v| -v)).then(local);
        for cube in part.cubes {
            add_cube_faces(&mut output.quads, *cube, atlas, texture, matrix, faces);
        }
        for child in part.children {
            visit(
                output,
                child,
                (part.pivot, local),
                atlas,
                texture,
                pose,
                faces,
            );
        }
    }
    for part in parts {
        visit(output, part, ([0.0; 3], root), atlas, texture, pose, faces);
    }
}

pub(super) fn resting(part: &Part) -> ([f32; 3], [f32; 3]) {
    (part.rotation, [0.0; 3])
}

pub(crate) fn add_cube(
    output: &mut BlockModel,
    cube: Cube,
    atlas: [f32; 2],
    texture: u16,
    matrix: Matrix,
) {
    add_cube_faces(
        &mut output.quads,
        cube,
        atlas,
        texture,
        matrix,
        &FaceDirection::ALL,
    );
}

/// Append a Y-up entity-atlas cuboid, including inflation and vanilla mirroring.
/// Coordinates must be finite and ordered. `matrix` is row-major affine, acting
/// on column vectors; UVs use the undeformed dimensions and the supplied atlas.
pub fn append_entity_cuboid(
    quads: &mut Vec<ModelQuad>,
    cuboid: Cube,
    atlas: [f32; 2],
    texture: u16,
    matrix: [[f32; 4]; 4],
) {
    add_cube_faces(
        quads,
        cuboid,
        atlas,
        texture,
        Matrix(matrix),
        &FaceDirection::ALL,
    );
}

fn add_cube_faces(
    output: &mut Vec<ModelQuad>,
    cube: Cube,
    atlas: [f32; 2],
    texture: u16,
    matrix: Matrix,
    faces: &[FaceDirection],
) {
    let from = cube.from.map(|v| v - cube.inflate);
    let to = cube.to.map(|v| v + cube.inflate);
    let [w, h, d] = std::array::from_fn(|a| cube.to[a] - cube.from[a]);
    let [u, v] = cube.uv;
    let [x1, y1, z1] = from;
    let [x2, y2, z2] = to;
    let mirrored = matrix.mirrored();
    for &face in faces {
        let (mut vertices, rect) = match face {
            FaceDirection::Down => (
                [[x1, y1, z2], [x1, y1, z1], [x2, y1, z1], [x2, y1, z2]],
                [u + d + w, v, u + d + w + w, v + d],
            ),
            FaceDirection::Up => (
                [[x1, y2, z1], [x1, y2, z2], [x2, y2, z2], [x2, y2, z1]],
                [u + d, v, u + d + w, v + d],
            ),
            FaceDirection::North => (
                [[x1, y1, z1], [x1, y2, z1], [x2, y2, z1], [x2, y1, z1]],
                [u + d, v + d, u + d + w, v + d + h],
            ),
            FaceDirection::South => (
                [[x2, y1, z2], [x2, y2, z2], [x1, y2, z2], [x1, y1, z2]],
                [u + d + w + d, v + d, u + d + w + d + w, v + d + h],
            ),
            FaceDirection::West => (
                [[x1, y1, z2], [x1, y2, z2], [x1, y2, z1], [x1, y1, z1]],
                [u, v + d, u + d, v + d + h],
            ),
            FaceDirection::East => (
                [[x2, y1, z1], [x2, y2, z1], [x2, y2, z2], [x2, y1, z2]],
                [u + d + w, v + d, u + d + w + d, v + d + h],
            ),
        };
        let axes = match face {
            FaceDirection::Up | FaceDirection::Down => [0, 2],
            FaceDirection::North | FaceDirection::South => [0, 1],
            _ => [1, 2],
        };
        if axes.into_iter().any(|a| from[a] == to[a]) {
            continue;
        }
        let mut uv = vertices.map(|p| {
            let (a, b) = match face {
                FaceDirection::Down | FaceDirection::Up => {
                    ((p[0] - x1) / (x2 - x1), (z2 - p[2]) / (z2 - z1))
                }
                FaceDirection::North => ((x2 - p[0]) / (x2 - x1), (y2 - p[1]) / (y2 - y1)),
                FaceDirection::South => ((p[0] - x1) / (x2 - x1), (y2 - p[1]) / (y2 - y1)),
                FaceDirection::West => ((z2 - p[2]) / (z2 - z1), (y2 - p[1]) / (y2 - y1)),
                FaceDirection::East => ((p[2] - z1) / (z2 - z1), (y2 - p[1]) / (y2 - y1)),
            };
            [
                (rect[0] + a * (rect[2] - rect[0])) / atlas[0],
                (rect[1] + b * (rect[3] - rect[1])) / atlas[1],
            ]
        });
        if cube.mirror {
            // Vanilla swaps X bounds before constructing the polygons, then
            // reverses their winding. This swaps west/east atlas faces too;
            // flipping only U on each final face is not equivalent.
            for p in &mut vertices {
                p[0] = x1 + x2 - p[0];
            }
            vertices.reverse();
            uv.reverse();
        }
        vertices = vertices.map(|p| matrix.point(p));
        if mirrored {
            vertices.reverse();
            uv.reverse();
        }
        let normal = normal(vertices);
        output.push(ModelQuad {
            vertices,
            normal,
            face: nearest_face(normal),
            cullface: None,
            uv,
            texture,
            tint: Rgba::WHITE,
            layer: None,
            shade: true,
        });
    }
}

pub(crate) fn cube(from: [f32; 3], to: [f32; 3], uv: [f32; 2]) -> Cube {
    Cube {
        from,
        to,
        uv,
        inflate: 0.0,
        mirror: false,
    }
}

fn normal(p: [[f32; 3]; 4]) -> [f32; 3] {
    let a: [f32; 3] = std::array::from_fn(|i| p[1][i] - p[0][i]);
    let b: [f32; 3] = std::array::from_fn(|i| p[2][i] - p[0][i]);
    let n = [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ];
    let length = n.iter().map(|v| v * v).sum::<f32>().sqrt();
    n.map(|v| v / length)
}

fn nearest_face(n: [f32; 3]) -> FaceDirection {
    FaceDirection::ALL
        .into_iter()
        .max_by(|a, b| {
            let dot = |f: FaceDirection| (0..3).map(|i| f.normal()[i] * n[i]).sum::<f32>();
            dot(*a).total_cmp(&dot(*b))
        })
        .unwrap()
}

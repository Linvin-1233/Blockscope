use super::{QuadPoint, QuadRender};

pub(in crate::rasterizer) trait Store<P: QuadPoint> {
    fn reset(&mut self, hint: usize);
    fn len(&self) -> usize;
    fn push(&mut self, face: QuadRender<P>);
}

impl<P: QuadPoint> Store<P> for Vec<QuadRender<P>> {
    fn reset(&mut self, hint: usize) {
        self.clear();
        self.reserve_exact(hint);
    }

    fn len(&self) -> usize {
        self.len()
    }

    fn push(&mut self, face: QuadRender<P>) {
        self.push(face);
    }
}

// Exact streaming stores XY and one f64 per face. For planes that value is
// the constant world coordinate. Otherwise it indexes the four vertex depths.
#[derive(Default)]
pub(in crate::rasterizer) struct Planar {
    faces: Vec<(QuadRender<[f64; 2]>, f64)>,
    depths: Vec<[f64; 4]>,
}

impl<P: Copy> QuadRender<P> {
    fn map<Q>(&self, f: impl FnMut(P) -> Q) -> QuadRender<Q> {
        QuadRender {
            scaled_display: self.scaled_display,
            plane: self.plane,
            points: self.points.map(f),
            color: self.color,
            shade: self.shade,
            ao: self.ao,
            uvs: self.uvs,
            texture: self.texture,
            layer: self.layer,
        }
    }
}

impl Store<[f64; 3]> for Planar {
    fn reset(&mut self, hint: usize) {
        self.faces.clear();
        self.depths.clear();
        self.faces.reserve_exact(hint);
    }

    fn len(&self) -> usize {
        self.faces.len()
    }

    fn push(&mut self, face: QuadRender<[f64; 3]>) {
        let z = face.points.map(|p| p[2]);
        let depth = if face.plane == 0 {
            // The table itself is indexed by u32, whose values are exact in f64.
            let index = self.depths.len();
            self.depths.push(z);
            index as f64
        } else {
            // Match Plane::unpack's addition order. Plane rasterization computes
            // depth from the ray, so it never interpolates the original z slots.
            z[0] + z[1] + z[2]
        };
        self.faces.push((face.map(|[x, y, _]| [x, y]), depth));
    }
}

#[cfg(test)]
#[test]
fn mixed_faces_preserve_plane_residuals_and_vertex_depths() {
    let mut table = Planar::default();
    let mut face = QuadRender {
        scaled_display: false,
        plane: 0,
        points: [1., 2., 3., 4.].map(|z| [z, -z, z]),
        color: [255; 4],
        shade: 1.,
        ao: [3; 4],
        uvs: [[0; 2]; 4],
        texture: blockscope_mesh::NO_TEXTURE,
        layer: blockscope_mesh::RenderLayer::Opaque,
    };
    table.push(face.clone());
    face.plane = 2;
    face.points = [29_000_000., 0.25, 0.000000003725290298461914, 19.].map(|z| [z, -z, z]);
    table.push(face.clone());
    face.plane = 0;
    table.push(face.clone());
    assert_eq!(table.get(0).points.map(|p| p[2]), [1., 2., 3., 4.]);
    let packed = table.get(1);
    assert_eq!(packed.plane, 2);
    assert_eq!(
        packed.points.map(|[x, y, _]| [x, y]),
        face.points.map(|[x, y, _]| [x, y])
    );
    assert_eq!(packed.points[0][2], 29_000_000.25_f64.next_up());
    assert_eq!(table.get(2).points, face.points);
}

impl Planar {
    pub(in crate::rasterizer) fn capacity(&self) -> usize {
        self.faces.capacity()
    }

    #[inline]
    pub(in crate::rasterizer) fn get(&self, index: u32) -> QuadRender<[f64; 3]> {
        let (face, d) = &self.faces[index as usize];
        let z = if face.plane == 0 {
            self.depths[*d as usize]
        } else {
            [*d, 0., 0., 0.]
        };
        let mut i = 0;
        face.map(|[x, y]| {
            i += 1;
            [x, y, z[i - 1]]
        })
    }
}

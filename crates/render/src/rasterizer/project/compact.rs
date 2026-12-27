//! Keep the 36-byte vertex payload even when an edge is almost on a sample.
use super::{Camera, Triangle};
use crate::depth::Plane;

// 0 is projected XYZ, 1..=3 carry a packed constant-axis depth.
const LOCAL: u8 = 4;

fn restore(p: [f32; 3], origin: [f64; 3]) -> [f64; 3] {
    std::array::from_fn(|i| origin[i] + f64::from(p[i]))
}

// Make one decision for both triangles so their shared edge cannot split.
// A rounded origin also preserves small offsets in translated builds.
pub(crate) fn lossless_points(world: [[f64; 3]; 4], camera: &Camera) -> Option<[[f32; 3]; 4]> {
    let origin = camera.rounded_center();
    let mut points = [[0.; 3]; 4];
    for (dst, p) in points.iter_mut().zip(world) {
        *dst = std::array::from_fn(|i| (p[i] - origin[i]) as f32);
        if restore(*dst, origin) != p {
            return None;
        }
    }
    Some(points)
}

pub(super) fn encode(
    local: Option<&[[f32; 3]; 4]>,
    indices: [usize; 3],
    world: &[[f64; 3]; 4],
    mut projected: [[f64; 3]; 3],
    camera: &Camera,
) -> (u8, [[f32; 3]; 3]) {
    if let Some(local) = local {
        return (LOCAL, indices.map(|i| local[i]));
    }
    // Keep the original representation for fast mode and non-reversible quads.
    let tag = Plane::pack(&indices.map(|i| world[i]), camera, &mut projected);
    (tag, projected.map(|p| p.map(|v| v as f32)))
}

impl Triangle {
    pub(in crate::rasterizer) fn cpu_geometry(
        &self,
        camera: &Camera,
    ) -> ([[f64; 3]; 3], Option<Plane>) {
        if self.plane == LOCAL {
            let origin = camera.rounded_center();
            let world = self.points.map(|p| restore(p, origin));
            (
                world.map(|p| camera.project(p)),
                Plane::through(&world, camera),
            )
        } else {
            let points = self.points_f64();
            (points, Plane::unpack(self.plane, &points))
        }
    }
}

#[cfg(test)]
mod origin_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use blockscope_scene::Bounds;

    #[test]
    fn translated_vertices_survive_spill_and_unrepresentable_quads_keep_projected_points() {
        for offset in [-29_000_000, 29_000_000] {
            let camera = Camera::new(
                &Bounds {
                    min: [offset; 3],
                    max_exclusive: [offset + 1; 3],
                },
                &Default::default(),
            )
            .unwrap();
            let mut world = [
                [0., 0., 0.125],
                [1., 0., 0.125],
                [1., 1., 0.125],
                [0., 1., 0.125],
            ]
            .map(|p| p.map(|v| offset as f64 + v));
            let ids = [0, 1, 2];
            let projected = ids.map(|i| camera.project(world[i]));
            let local = lossless_points(world, &camera);
            let mut t = Triangle::for_test(0.25);
            (t.plane, t.points) = encode(local.as_ref(), ids, &world, projected, &camera);
            assert_eq!(t.plane, LOCAL);
            let (tile, restored) = Triangle::decode_record(&t.encode_record(123));
            let (points, plane) = restored.cpu_geometry(&camera);
            assert_eq!(tile, 123);
            assert_eq!(points, projected);
            assert!(plane.is_some());
            assert_eq!(restored.depth_key, 0.25);

            // Even an inexact fourth vertex rules out local storage for triangle 0.
            world[3][0] = camera.center()[0].round() + 0.75 + 1e-8;
            let local = lossless_points(world, &camera);
            assert!(local.is_none());
            (t.plane, t.points) = encode(local.as_ref(), ids, &world, projected, &camera);
            assert_eq!(t.plane, 3);
            let (points, plane) = t.cpu_geometry(&camera);
            assert!(plane.is_some());
            for (p, q) in points.iter().zip(projected) {
                assert_eq!(p[..2], q.map(|v| f64::from(v as f32))[..2]);
            }
        }
    }
}

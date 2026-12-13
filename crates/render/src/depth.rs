//! Depth of a face on a constant world-coordinate plane.
//!
//! Interpolating a separate depth for every triangle can move two coplanar
//! faces to opposite sides of the depth test, even with f64 vertices.
use crate::Camera;

#[derive(Clone, Copy, Debug)]
pub(crate) struct Plane {
    axis: usize,
    coordinate: f64,
}

impl Plane {
    pub fn through<const N: usize>(world: &[[f64; 3]; N], camera: &Camera) -> Option<Self> {
        for axis in 0..3 {
            let coordinate = world[0][axis];
            if world[1..].iter().all(|p| p[axis] == coordinate)
                && camera.forward()[axis].abs() > 8. * f64::EPSILON
            {
                return Some(Self { axis, coordinate });
            }
        }
        None
    }

    pub fn depth(self, camera: &Camera, xy: [f64; 2]) -> f64 {
        let a = self.axis;
        (self.coordinate - camera.ray_origin_component(a, xy)) / camera.forward()[a]
    }

    // An axis-aligned face needs one world coordinate instead of separate vertex
    // depths. Store an exact expansion in the existing three depth slots,
    // including on the compact f32 path. XY and the sort key stay unchanged.
    pub fn pack<const N: usize>(
        world: &[[f64; 3]; N],
        camera: &Camera,
        points: &mut [[f64; 3]; N],
    ) -> u8 {
        let Some(plane) = Self::through(world, camera) else {
            return 0;
        };
        let high = f64::from(plane.coordinate as f32);
        let low = f64::from((plane.coordinate - high) as f32);
        let tail = f64::from((plane.coordinate - high - low) as f32);
        if high + low + tail != plane.coordinate {
            return 0;
        }
        points[0][2] = high;
        points[1][2] = low;
        points[2][2] = tail;
        plane.axis as u8 + 1
    }

    pub fn unpack<const N: usize>(tag: u8, points: &[[f64; 3]; N]) -> Option<Self> {
        (1..=3).contains(&tag).then(|| Self {
            axis: usize::from(tag - 1),
            coordinate: points[0][2] + points[1][2] + points[2][2],
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::RenderOptions;
    use blockscope_scene::Bounds;

    #[test]
    fn packed_coordinate_survives_f32_storage_without_collapsing_close_faces() {
        let camera = Camera::new(
            &Bounds {
                min: [0; 3],
                max_exclusive: [1; 3],
            },
            &RenderOptions::default(),
        )
        .unwrap();
        for coordinate in [
            -29_000_000. + 0.125,
            16_777_216. + 0.25,
            1. + f64::from(f32::EPSILON),
        ] {
            let world = [
                [0., 0., coordinate],
                [1., 0., coordinate],
                [1., 1., coordinate],
            ];
            let mut pts = world.map(|v| camera.project(v));
            let tag = Plane::pack(&world, &camera, &mut pts);
            let stored = pts.map(|p| p.map(|v| f64::from(v as f32)));
            let plane = Plane::unpack(tag, &stored).unwrap();
            assert_eq!(plane.axis, 2);
            assert_eq!(plane.coordinate, coordinate);
        }
    }
}

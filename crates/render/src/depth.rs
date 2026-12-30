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
    // Parallel planes have the same order on every camera ray.
    pub(crate) fn order(self, camera: &Camera) -> f64 {
        self.coordinate * camera.forward()[self.axis].signum()
    }

    pub(crate) fn axis(self) -> usize {
        self.axis
    }

    // With a shared axis the same ray component is subtracted from every
    // coordinate. This order holds for every sample, even after rounding.
    pub(crate) fn nearer(self, other: Self, camera: &Camera) -> Self {
        debug_assert_eq!(self.axis, other.axis);
        if (self.coordinate < other.coordinate) == (camera.forward()[self.axis] > 0.) {
            self
        } else {
            other
        }
    }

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

    // Ray depth is monotone in each screen coordinate. Evaluate it at the
    // nearest sample corner, with exactly the same rounding as the pixel loop.
    pub fn nearest_depth(self, camera: &Camera, min: [i32; 2], max: [i32; 2]) -> f64 {
        let a = self.axis;
        let forward = camera.forward()[a].is_sign_negative();
        let x = if camera.right()[a].is_sign_negative() == forward {
            max[0]
        } else {
            min[0]
        };
        // Increasing screen y goes against camera up.
        let y = if camera.up()[a].is_sign_negative() == forward {
            min[1]
        } else {
            max[1]
        };
        self.depth(camera, [f64::from(x) + 0.5, f64::from(y) + 0.5])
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
        let Some([high, low, tail]) = plane.packed_coordinate() else {
            return 0;
        };
        points[0][2] = high;
        points[1][2] = low;
        points[2][2] = tail;
        plane.axis as u8 + 1
    }

    /// An exact coordinate expansion whose components survive either point precision.
    #[inline]
    pub(crate) fn packed_coordinate(self) -> Option<[f64; 3]> {
        let high = f64::from(self.coordinate as f32);
        if high == self.coordinate {
            return Some([high, 0., 0.]);
        }
        let low = f64::from((self.coordinate - high) as f32);
        let tail = f64::from((self.coordinate - high - low) as f32);
        (high + low + tail == self.coordinate).then_some([high, low, tail])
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
    fn nearest_sample_matches_exhaustive_plane_depth_for_each_view_direction() {
        let bounds = Bounds {
            min: [29_000_000, -10, -29_000_000],
            max_exclusive: [29_000_032, 22, -28_999_968],
        };
        for yaw in [0.0, 37.0, 130.0, 225.0, 310.0] {
            for elevation in [-42.0, 0.0, 31.0] {
                let camera = Camera::new(
                    &bounds,
                    &RenderOptions {
                        yaw,
                        elevation,
                        ..RenderOptions::default()
                    },
                )
                .unwrap();
                for (axis, min) in bounds.min.into_iter().enumerate() {
                    if camera.forward()[axis].abs() <= 8.0 * f64::EPSILON {
                        continue;
                    }
                    let plane = Plane {
                        axis,
                        coordinate: min as f64 + 0.125,
                    };
                    let mut nearest = f64::INFINITY;
                    for y in 27..=39 {
                        for x in 13..=29 {
                            let xy = [f64::from(x) + 0.5, f64::from(y) + 0.5];
                            nearest = nearest.min(plane.depth(&camera, xy));
                        }
                    }
                    assert_eq!(plane.nearest_depth(&camera, [13, 27], [29, 39]), nearest);
                }
            }
        }
    }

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

use super::Camera;
use blockscope_mesh::{DisplayScale, Quad};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub(in crate::rasterizer) enum Sampling {
    Regular,
    Edges,
    Filter,
    Average,
}

impl Sampling {
    pub(in crate::rasterizer) fn for_quad(quad: &Quad, camera: &Camera) -> Self {
        match quad.display_scale() {
            DisplayScale::None => Self::Regular,
            DisplayScale::Enlarged => Self::Edges,
            // A subpixel block axis needs the last mip across the entire
            // model. Otherwise long merged rectangles regain a visible rim
            // wherever the narrow axis rotates away from the sampled face.
            DisplayScale::Reduced { shift: n, .. }
                if n > 0 && camera.scale() < camera.supersample * 2f64.powi(i32::from(n)) =>
            {
                Self::Average
            }
            DisplayScale::Reduced { .. } => Self::Filter,
        }
    }

    // Quantize only the screen displacement along a subpixel sheet's
    // thickness. A slanted ray otherwise mixes neighbouring colour stacks
    // when their individual layers are separated by fractions of a pixel.
    // Keep the actual world planes and depth keys for visibility and order.
    pub(super) fn align(
        self,
        quad: &Quad,
        camera: &Camera,
        world: &[[f64; 3]; 4],
        points: &mut [[f64; 3]; 4],
    ) -> bool {
        if self != Self::Average {
            return false;
        }
        let DisplayScale::Reduced { thin_axis, .. } = quad.display_scale() else {
            return false;
        };
        let axis = thin_axis as usize;
        if axis >= 3 || camera.forward()[axis] == 0. {
            return false;
        }
        let delta = [camera.right()[axis], -camera.up()[axis]];
        if delta == [0.; 2] {
            return false;
        }
        for (p, w) in points.iter_mut().zip(world) {
            let distance = (w[axis] - camera.center()[axis]) * camera.scale();
            for i in 0..2 {
                let offset = distance * delta[i];
                p[i] += (offset / camera.supersample).round() * camera.supersample - offset;
            }
        }
        true
    }

    pub(in crate::rasterizer) fn decode(value: u8) -> Self {
        [Self::Regular, Self::Edges, Self::Filter, Self::Average][usize::from(value & 3)]
    }

    pub(in crate::rasterizer) fn filtered(self) -> bool {
        matches!(self, Self::Filter | Self::Average)
    }
}

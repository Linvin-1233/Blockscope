use super::{atlas, backend, compact};
use crate::RenderError;
use blockscope_mesh::{MeshPage, PageMesher};
use std::sync::Arc;
use wgpu::util::DeviceExt;

/// All residency paths validate pages before encoding, including background
/// meshing and refinement.
#[derive(Clone)]
pub(super) struct GpuPageMesher<'a> {
    pub(super) mesher: PageMesher<'a>,
    pub(super) portal_effect_ids: Arc<[u16]>,
}

impl GpuPageMesher<'_> {
    pub(super) fn build_page(&mut self, origin: [i32; 3]) -> Result<MeshPage, RenderError> {
        let page = self
            .mesher
            .build_page(origin)
            .map_err(|error| RenderError::invalid(format!("page mesh failed: {error}")))?;
        atlas::check_portal_effects(std::slice::from_ref(&page), &self.portal_effect_ids)?;
        Ok(page)
    }
}

pub(super) fn build_face_shade_bind_group(
    device: &wgpu::Device,
    context: &backend::GpuContext,
    lighting: crate::LightingProfile,
) -> (wgpu::Buffer, wgpu::BindGroup) {
    let shades = compact::FaceShades::new(lighting);
    let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("blockscope gpu page face shades"),
        contents: bytemuck::bytes_of(&shades),
        usage: wgpu::BufferUsages::UNIFORM,
    });
    let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("blockscope gpu page face shade bind group"),
        layout: &context.face_shade_layout,
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: buffer.as_entire_binding(),
        }],
    });
    (buffer, bind_group)
}

// Driver and staging headroom also covers arena capacity ahead of its charge.
// On the 4 GB reference card 25 and 32 percent both failed on 000001 at a
// 2048 MB request; 40 percent kept the buffers and atlas in the working set.
const DRIVER_HEADROOM_PERCENT: u64 = 40;

pub(super) fn page_geometry_cap(working_set_bytes: u64, fixed_bytes: u64) -> u64 {
    let headroom = working_set_bytes.saturating_mul(DRIVER_HEADROOM_PERCENT) / 100;
    working_set_bytes
        .saturating_sub(fixed_bytes)
        .saturating_sub(headroom)
}

#[cfg(test)]
mod tests {
    use super::page_geometry_cap;
    const MB: u64 = 1024 * 1024;

    #[test]
    fn cap_subtracts_fixed_bytes_and_headroom_from_the_working_set() {
        let headroom = 2048 * MB * 40 / 100;
        assert_eq!(
            page_geometry_cap(2048 * MB, 300 * MB),
            2048 * MB - 300 * MB - headroom
        );
    }

    #[test]
    fn cap_is_zero_when_fixed_bytes_exceed_the_working_set() {
        assert_eq!(page_geometry_cap(1024 * MB, 2048 * MB), 0);
        assert_eq!(page_geometry_cap(0, 0), 0);
    }

    #[test]
    fn cap_is_an_upper_bound_not_a_pre_allocation() {
        let cap = page_geometry_cap(4 * 1024 * MB, 256 * MB);
        assert!(
            cap > 1024 * MB,
            "a 4 GB working set must hold more than 1 GB of pages"
        );
        assert!(cap < 3 * 1024 * MB, "and must leave the headroom out");
    }
}

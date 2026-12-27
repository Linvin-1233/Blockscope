use crate::{Transform, attachment::AttachmentOutput, quad::EntityQuad};
use blockscope_material::{MaterialKind, MaterialSnapshot};
use blockscope_mesh::{BlockCatalog, NO_TEXTURE, RenderLayer, block_entity_geometry};
use blockscope_scene::BlockStateKey;

pub(crate) struct WornHead {
    pub(crate) state: BlockStateKey,
    pub(crate) baby: bool,
    pub(crate) invisible: bool,
    pub(crate) offline_profile: bool,
}

#[derive(Default)]
pub(crate) struct WornHeadIssues {
    pub(crate) missing_atlas: bool,
    pub(crate) offline_profile: bool,
}

impl WornHead {
    pub(crate) fn append(
        &self,
        materials: Option<&MaterialSnapshot>,
        root: Transform,
        output: &mut AttachmentOutput,
    ) -> WornHeadIssues {
        let Some(geometry) = block_entity_geometry(&self.state) else {
            return WornHeadIssues::default();
        };
        let prepared = materials
            .filter(|materials| materials.contains(&self.state))
            .map(|materials| materials.resolve(&self.state));
        // The typed standing skull preloads the native atlas, including the
        // bundled default player skin. Never use an NBT-supplied asset path
        // or take a texture from a replacement blockstate model.
        let atlas = materials
            .and_then(|m| m.info_for(&self.state))
            .filter(|info| info.kind == MaterialKind::Fallback && info.textured)
            .and_then(|_| prepared.as_ref())
            .and_then(|block| {
                block
                    .model
                    .quads
                    .iter()
                    .find_map(|quad| (quad.texture != NO_TEXTURE).then_some(quad.texture))
            });
        let color = prepared.map_or([255; 4], |block| block.color.to_array());
        let transform = worn_head_transform(self.baby, self.invisible)
            .then(Transform::scale([16.0; 3]))
            .then(root);
        for face in &geometry.model.quads {
            let mut quad = EntityQuad::from_model_quad(face, 1.0 / 16.0, RenderLayer::Cutout);
            quad.texture = atlas.unwrap_or(NO_TEXTURE);
            quad.color = if atlas.is_some() { [255; 4] } else { color };
            quad.shade = false;
            quad.transform(transform);
            output.quads.push(quad);
        }
        output.attachments += 1;
        WornHeadIssues {
            missing_atlas: atlas.is_none(),
            offline_profile: self.offline_profile,
        }
    }
}

fn worn_head_transform(baby: bool, invisible: bool) -> Transform {
    // The baked cube is the head and has a zero local pose in both models.
    // CustomHeadLayer scales by 16/19 before its skull offset and by 19/16
    // afterwards. The net scale is one; the outer renderer already supplies
    // the age/size scale. Standing skull geometry has the same Y-up basis.
    let shell_shift = if baby { 1.24 } else { 0.98 };
    let visible_sink = if invisible { 0.0 } else { 1.0 / 16.0 };
    let height = 1.501 - shell_shift + visible_sink - (16.0 / 19.0) * 0.625;
    Transform::translation([-0.5, height, -0.5])
}

use super::{TextureFilter, TextureSet};
use crate::MaterialError;
use blockscope_mesh::{NO_TEXTURE, RenderLayer};
use std::sync::Arc;

/// Fragment and depth state carried by a prepared entity texture ID.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntityTexturePass {
    DragonBody,
    DragonExplosion { threshold: u8 },
    DragonDecal,
    DragonDissolve { mask: u16, threshold: u8 },
    DragonEyes { additive: bool },
}

impl EntityTexturePass {
    pub fn layer(self) -> RenderLayer {
        match self {
            Self::DragonEyes { .. } => RenderLayer::Translucent,
            _ => RenderLayer::Cutout,
        }
    }

    pub fn culls_backfaces(self) -> bool {
        matches!(self, Self::DragonEyes { .. })
    }

    pub fn sample(
        self,
        textures: &TextureSet,
        texture: u16,
        uv: [f32; 2],
        filter: TextureFilter,
        lit_color: [f32; 4],
    ) -> Option<[f32; 4]> {
        let texel = textures.get(texture)?.sample(uv, filter)?;
        let alpha = texel[3];
        match self {
            Self::DragonExplosion { threshold } => {
                return (alpha >= normalized_alpha(threshold)).then_some(texel);
            }
            Self::DragonEyes { additive } => {
                return (alpha > 0.0 || (additive && texel[..3] != [0.0; 3])).then_some(texel);
            }
            Self::DragonDissolve { mask, threshold } => {
                if textures.get(mask)?.sample(uv, filter)?[3] > normalized_alpha(threshold) {
                    return None;
                }
            }
            Self::DragonBody | Self::DragonDecal => {}
        }
        (alpha >= 0.1).then(|| std::array::from_fn(|i| texel[i] * lit_color[i]))
    }
}

fn normalized_alpha(value: u8) -> f32 {
    f32::from(value) * (1.0 / 255.0)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Metadata {
    pub texture: u16,
    pub pass: EntityTexturePass,
    per_face_lighting: bool,
}

impl Metadata {
    pub fn remap(mut self, mut map: impl FnMut(u16) -> Option<u16>) -> Option<Self> {
        self.texture = map(self.texture)?;
        if let EntityTexturePass::DragonDissolve { mask, threshold } = self.pass {
            self.pass = EntityTexturePass::DragonDissolve {
                mask: map(mask)?,
                threshold,
            };
        }
        Some(self)
    }
}

impl TextureSet {
    pub fn has_entity_texture_passes(&self) -> bool {
        !self.entity_passes.is_empty()
    }

    pub fn entity_texture_pass(&self, id: u16) -> Option<EntityTexturePass> {
        self.entity_passes.get(&id).map(|entry| entry.pass)
    }

    /// The lighting normal for a visible backface, or `None` for culled surfaces.
    pub fn entity_backface_normal(&self, id: u16, normal: [f32; 3]) -> Option<[f32; 3]> {
        let entry = self.entity_passes.get(&id)?;
        if entry.pass.culls_backfaces() {
            return None;
        }
        Some(if entry.per_face_lighting {
            normal.map(|value| -value)
        } else {
            normal
        })
    }

    pub(crate) fn insert_entity_texture_pass(
        &mut self,
        texture: u16,
        pass: EntityTexturePass,
        data_version: i32,
    ) -> Option<u16> {
        // PER_FACE_LIGHTING starts on entity_cutout_no_cull in 1.21.9.
        // The separate decal keeps its original normal through 1.21.11.
        let per_face_lighting = match pass {
            EntityTexturePass::DragonBody => data_version >= 4554,
            EntityTexturePass::DragonDissolve { .. } => true,
            _ => false,
        };
        self.insert_entity_metadata(Metadata {
            texture,
            pass,
            per_face_lighting,
        })
    }

    pub(super) fn insert_entity_metadata(&mut self, metadata: Metadata) -> Option<u16> {
        let Metadata { texture, pass, .. } = metadata;
        let ordinary = |id: u16| {
            self.get(id).is_some()
                && self.portal_inputs(id).is_none()
                && !self.entity_passes.contains_key(&id)
        };
        if !ordinary(texture)
            || matches!(pass, EntityTexturePass::DragonDissolve { mask, .. } if !ordinary(mask))
        {
            return None;
        }
        if let Some((&id, _)) = self.entity_passes.iter().find(|(_, old)| **old == metadata) {
            return Some(id);
        }
        if self.textures.len() >= usize::from(NO_TEXTURE) {
            self.budget.record_error(MaterialError::limit(
                "entity material pass texture ID limit exceeded",
            ));
            return None;
        }
        self.check_set_capacity(0)?;
        let id = u16::try_from(self.textures.len()).ok()?;
        self.textures
            .push(Arc::clone(&self.textures[usize::from(texture)]));
        self.transparency.push(self.has_transparency(texture));
        self.effects.push(None);
        self.entity_passes.insert(id, metadata);
        self.identity = Arc::new(());
        Some(id)
    }
}

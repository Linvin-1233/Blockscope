use super::{AssetSource, MaterialError, Texture, TextureSet};
use blockscope_mesh::NO_TEXTURE;
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct PortalMetadata {
    pub sky: u16,
    pub portal: u16,
    pub layers: u8,
}

/// The two locally supplied textures and exact static layer count of the modern
/// end-portal material. Renderers must use projected coordinates, ignore source
/// alpha and vertex lighting, and write opaque depth. This is not a baked image.
#[derive(Debug, Clone, Copy)]
pub struct PortalEffect<'a> {
    pub sky: &'a Texture,
    pub portal: &'a Texture,
    pub layers: u8,
}

impl TextureSet {
    /// Whether a renderer needs the projected end-portal material capability.
    #[inline]
    pub const fn has_effects(&self) -> bool {
        self.effect_count != 0
    }

    /// Sky ID, portal ID and layer count in this set, after any texture remapping.
    pub fn portal_inputs(&self, id: u16) -> Option<(u16, u16, u8)> {
        let effect = self.effects.get(usize::from(id)).copied().flatten()?;
        Some((effect.sky, effect.portal, effect.layers))
    }

    /// Resolve material metadata once per surface, not once per texel.
    #[inline]
    pub fn portal_effect(&self, id: u16) -> Option<PortalEffect<'_>> {
        let (sky, portal, layers) = self.portal_inputs(id)?;
        Some(PortalEffect {
            sky: self.get(sky)?,
            portal: self.get(portal)?,
            layers,
        })
    }

    /// Prepare the phase-zero programmable portal material used by the target
    /// versions: 15 portal layers, or 16 for a gateway. Only local resources are
    /// loaded; a missing/invalid input or exceeded request quota is an error.
    pub fn load_portal_effect(
        &mut self,
        source: &AssetSource,
        gateway: bool,
    ) -> Result<u16, MaterialError> {
        let sky = self.load(source, "environment/end_sky");
        source.check_texture_budget()?;
        let sky = sky.ok_or_else(|| {
            MaterialError::read(
                "portal material requires a valid local texture environment/end_sky.png",
            )
        })?;
        let portal = self.load_either(source, "entity/end_portal/end_portal", "entity/end_portal");
        source.check_texture_budget()?;
        let portal = portal.ok_or_else(|| MaterialError::read(
            "portal material requires a valid local texture entity/end_portal/end_portal.png or entity/end_portal.png",
        ))?;
        let id = self.insert_portal_effect(sky, portal, gateway);
        source.check_texture_budget()?;
        id.ok_or_else(|| MaterialError::limit("portal material texture ID limit exceeded"))
    }

    /// Register already validated local/generated inputs without copying pixels.
    /// Inputs must be ordinary textures in this set. Repeated registration keeps
    /// a stable ID; source alpha does not make the resulting material translucent.
    pub fn insert_portal_effect(&mut self, sky: u16, portal: u16, gateway: bool) -> Option<u16> {
        self.budget.check().ok()?;
        if self.effects.get(usize::from(sky))?.is_some()
            || self.effects.get(usize::from(portal))?.is_some()
            || self.entity_texture_pass(sky).is_some()
            || self.entity_texture_pass(portal).is_some()
        {
            return None;
        }
        let effect = PortalMetadata {
            sky,
            portal,
            layers: if gateway { 16 } else { 15 },
        };
        if let Some(id) = self.effects.iter().position(|old| *old == Some(effect)) {
            return u16::try_from(id).ok();
        }
        if self.textures.len() >= usize::from(NO_TEXTURE) {
            self.budget.record_error(MaterialError::limit(
                "portal material texture ID limit exceeded",
            ));
            return None;
        }
        self.check_set_capacity(0)?;
        let id = u16::try_from(self.textures.len()).ok()?;
        // The ID slot aliases the real sky allocation. It carries no invented
        // pixels, and its dependencies remain ordinary slots for atlas/remap
        // accounting. Projected effects deliberately cannot use sample(id, uv).
        self.textures
            .push(Arc::clone(&self.textures[usize::from(sky)]));
        self.transparency.push(false);
        self.effects.push(Some(effect));
        self.effect_count += 1;
        self.identity = Arc::new(());
        Some(id)
    }
}

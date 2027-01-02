use super::{
    BlockModel, BlockStateKey, MaterialSet, NO_TEXTURE, PackResolution, RenderLayer, Rgba,
    select_variants, tint_for,
};
use crate::json::Variant;
use std::collections::HashMap;
use std::sync::Arc;

// build_model only reads the state through tint_for, which distinguishes
// untinted faces from tinted faces but treats all present indices alike.
pub(super) type Models = HashMap<(Vec<Variant>, Rgba, RenderLayer), Arc<BlockModel>>;

impl MaterialSet {
    pub(super) fn shared_model(
        &self,
        state: &BlockStateKey,
        layer: RenderLayer,
    ) -> Option<PackResolution> {
        let file = self.blockstate(&state.name)?;
        let variants = if state.name == "minecraft:cauldron"
            && !state.properties.contains_key("level")
            && file.variants.contains_key("level=0")
        {
            let mut empty = state.clone();
            empty.properties.insert("level".into(), "0".into());
            select_variants(&file, &empty)
        } else {
            select_variants(&file, state)
        };
        if variants.is_empty() {
            // A multipart model can legitimately have no visible parts, e.g. a
            // wall with neither a post nor any sides. Keep variant misses distinct.
            if file.variants.is_empty()
                && !file.multipart.is_empty()
                && file
                    .multipart
                    .iter()
                    .all(|part| part.apply.first().is_some())
            {
                return Some(PackResolution {
                    model: Some(blockscope_mesh::empty_model()),
                    particle: None,
                });
            }
            self.diagnostics.borrow_mut().missing_models += 1;
            return None;
        }
        let append = crate::block_entity::append_only(state);
        let key = (variants, tint_for(state, Some(0)), layer);
        if !append && let Some(model) = self.shared.borrow().get(&key) {
            return Some(PackResolution {
                model: Some(Arc::clone(model)),
                particle: None,
            });
        }
        let missing = self.diagnostics.borrow().missing_models;
        let mut pack = self.pack_model(state, &key.0);
        let Some(model) = &mut pack.model else {
            return Some(pack);
        };
        let block = Arc::make_mut(model);
        if append
            && let Some((mut extra, true, _)) = crate::block_entity::build_block_entity_model(
                state,
                &self.source,
                &mut self.textures.borrow_mut(),
            )
        {
            block.quads.append(&mut extra.quads);
            block.is_full_cube = false;
        }
        self.apply_cutout(block, layer);
        // Failed loads must retain per-state diagnostics and retry semantics.
        if !append
            && self.diagnostics.borrow().missing_models == missing
            && self.source.check_texture_budget().is_ok()
        {
            self.shared.borrow_mut().insert(key, Arc::clone(model));
        }
        Some(pack)
    }

    pub(super) fn apply_cutout(&self, model: &mut BlockModel, layer: RenderLayer) {
        if layer == RenderLayer::Opaque {
            let textures = self.textures.borrow();
            for quad in &mut model.quads {
                if quad.layer.is_none()
                    && quad.texture != NO_TEXTURE
                    && textures.has_transparency(quad.texture)
                {
                    quad.layer = Some(RenderLayer::Cutout);
                }
            }
        }
    }
}

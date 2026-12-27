use crate::{AssetSource, TextureSet};
use blockscope_mesh::{BlockModel, NO_TEXTURE, RenderLayer, block_entity_geometry};
use blockscope_scene::BlockStateKey;

pub(crate) fn append_only(state: &BlockStateKey) -> bool {
    let name = state
        .name
        .strip_prefix("minecraft:")
        .or_else(|| (!state.name.contains(':')).then_some(state.name.as_str()));
    matches!(name, Some("bell" | "enchanting_table" | "lectern"))
}

/// Prepare a static block-entity atlas, accepting the verified legacy/modern
/// spelling of renamed resources without a false missing-texture diagnostic.
pub fn load_block_entity_texture(
    source: &AssetSource,
    textures: &mut TextureSet,
    path: &str,
) -> Option<u16> {
    let alternative = match path {
        "entity/banner_base" => "entity/banner/banner_base",
        "entity/enchanting_table_book" => "entity/enchantment/enchanting_table_book",
        "entity/copper_golem/copper_golem_exposed" => "entity/copper_golem/exposed_copper_golem",
        "entity/copper_golem/copper_golem_weathered" => {
            "entity/copper_golem/weathered_copper_golem"
        }
        "entity/copper_golem/copper_golem_oxidized" => "entity/copper_golem/oxidized_copper_golem",
        _ => return textures.load(source, path),
    };
    textures.load_either(source, path, alternative)
}

/// Resolve texture slots once during material preparation; meshing never reads
/// resources. Missing atlases retain the exact color-only geometry.
pub(crate) fn build_block_entity_model(
    state: &BlockStateKey,
    source: &AssetSource,
    textures: &mut TextureSet,
) -> Option<(BlockModel, bool, bool)> {
    let mut geometry = block_entity_geometry(state)?;
    let ids: Vec<_> = geometry
        .textures
        .iter()
        .map(|texture| load_block_entity_texture(source, textures, &texture.path))
        .collect();
    let textured = ids.iter().any(Option::is_some);
    for quad in &mut geometry.model.quads {
        let slot = quad.texture as usize;
        quad.texture = ids[slot].unwrap_or(NO_TEXTURE);
        quad.tint = geometry.textures[slot].tint;
        if ids[slot].is_some_and(|id| textures.has_transparency(id)) {
            quad.layer = Some(RenderLayer::Cutout);
        }
    }
    Some((geometry.model, geometry.append, textured))
}

use crate::{AssetSource, TextureSet};
use blockscope_mesh::BlockModel;
use blockscope_scene::BlockStateKey;

/// The same closed chest geometry drives both textured and ordinary fallback.
pub fn build_chest_model(
    state: &BlockStateKey,
    source: &AssetSource,
    textures: &mut TextureSet,
) -> Option<BlockModel> {
    let name = state
        .name
        .strip_prefix("minecraft:")
        .or_else(|| (!state.name.contains(':')).then_some(state.name.as_str()))?;
    if !(name == "chest"
        || name == "trapped_chest"
        || name == "ender_chest"
        || name.ends_with("_copper_chest")
        || name == "copper_chest")
    {
        return None;
    }
    crate::block_entity::build_block_entity_model(state, source, textures)
        .map(|(model, _, _)| model)
}

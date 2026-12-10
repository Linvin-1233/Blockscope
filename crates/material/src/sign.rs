use crate::{AssetSource, TextureSet};
use blockscope_mesh::{BlockModel, SignGeometry};
use blockscope_scene::BlockStateKey;

pub(crate) fn build_sign_model(
    state: &BlockStateKey,
    source: &AssetSource,
    textures: &mut TextureSet,
) -> Option<BlockModel> {
    let geometry = SignGeometry::from_state(state)?;
    let name = state.name.strip_prefix("minecraft:")?;
    let wood = name.strip_suffix(if geometry.wall { "_wall_sign" } else { "_sign" })?;
    let path = format!("entity/signs/{wood}");
    // Modern jars supply real block models instead of this legacy entity atlas.
    source
        .read(&format!("assets/minecraft/textures/{path}.png"))
        .ok()??;
    let texture = textures.load(source, &path)?;
    let mut quads = Vec::new();
    for part in geometry.parts() {
        let mut faces = crate::model::box_quads(part.from, part.to, part.uv, 64.0, texture);
        for q in &mut faces {
            q.vertices = q.vertices.map(|p| geometry.model_point(p));
            q.normal = geometry.model_normal(q.normal);
            for uv in &mut q.uv {
                uv[1] *= 2.0;
            }
        }
        quads.extend(faces);
    }
    Some(BlockModel {
        quads,
        is_full_cube: false,
        ambient_occlusion: false,
    })
}

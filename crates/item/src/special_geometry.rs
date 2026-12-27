use crate::{
    GeometryModel, ItemDiagnostics, ItemMeshKind, ItemModel, ItemStack, SpecialItemHandlers,
    SpecialItemModel, Transform, special_kind_available,
};
use blockscope_material::{AssetSource, TextureSet};

/// Resolve all reachable branches while IO is permitted. A descriptor is replaced
/// only after a real renderer produced its geometry; string registrations alone
/// never turn an unsupported model into a successful handler.
#[allow(clippy::too_many_arguments)]
pub(crate) fn prepare(
    model: &mut ItemModel,
    stack: &ItemStack,
    version: i32,
    source: &AssetSource,
    textures: &mut TextureSet,
    diagnostics: &mut ItemDiagnostics,
    handlers: &mut SpecialItemHandlers,
) {
    match model {
        ItemModel::Special(special) => {
            match build(special, stack, version, source, textures, diagnostics) {
                Ok(Some(geometry)) => {
                    handlers.register(special.kind.clone());
                    *model = ItemModel::Geometry(geometry);
                }
                Ok(None) => *model = ItemModel::Empty,
                Err(reason) => diagnostics
                    .special_model_issues
                    .push(format!("{}: {reason}", special.kind)),
            }
        }
        ItemModel::Composite(value) => {
            for model in &mut value.children {
                prepare(
                    model,
                    stack,
                    version,
                    source,
                    textures,
                    diagnostics,
                    handlers,
                );
            }
        }
        ItemModel::LegacySelect(value) => {
            prepare(
                &mut value.base,
                stack,
                version,
                source,
                textures,
                diagnostics,
                handlers,
            );
            for entry in &mut value.overrides {
                prepare(
                    &mut entry.model,
                    stack,
                    version,
                    source,
                    textures,
                    diagnostics,
                    handlers,
                );
            }
        }
        ItemModel::Select(value) => {
            for entry in &mut value.cases {
                prepare(
                    &mut entry.model,
                    stack,
                    version,
                    source,
                    textures,
                    diagnostics,
                    handlers,
                );
            }
            if let Some(model) = &mut value.fallback {
                prepare(
                    model,
                    stack,
                    version,
                    source,
                    textures,
                    diagnostics,
                    handlers,
                );
            }
        }
        ItemModel::Range(value) => {
            for entry in &mut value.entries {
                prepare(
                    &mut entry.model,
                    stack,
                    version,
                    source,
                    textures,
                    diagnostics,
                    handlers,
                );
            }
            if let Some(model) = &mut value.fallback {
                prepare(
                    model,
                    stack,
                    version,
                    source,
                    textures,
                    diagnostics,
                    handlers,
                );
            }
        }
        ItemModel::Condition(value) => {
            prepare(
                &mut value.on_true,
                stack,
                version,
                source,
                textures,
                diagnostics,
                handlers,
            );
            prepare(
                &mut value.on_false,
                stack,
                version,
                source,
                textures,
                diagnostics,
                handlers,
            );
        }
        ItemModel::Geometry(_) | ItemModel::Empty | ItemModel::Missing => (),
    }
}

fn build(
    special: &SpecialItemModel,
    stack: &ItemStack,
    version: i32,
    source: &AssetSource,
    textures: &mut TextureSet,
    diagnostics: &mut ItemDiagnostics,
) -> Result<Option<GeometryModel>, String> {
    if !special_kind_available(&special.kind, version) {
        return Err(format!("renderer is unavailable in data version {version}"));
    }
    if special.kind == "end_cube" {
        return Err("EndCubeSpecialRenderer requires the vanilla projected multilayer endPortal/endGateway shader; ModelQuad has no effect-material contract".into());
    }
    if special.kind == "bundle/selected_item" {
        // The saved codec restores selectedItem=-1. Selection is transient GUI
        // state, and ItemRenderContext's boolean cannot identify the selected stack.
        return Err("selected item index is transient BundleContents state absent from saved components and ItemRenderContext; never substitute invisible inventory item zero".into());
    }
    let (mut geometry, placement) = crate::special_shapes::build(special, stack, version)?;
    crate::special_components::apply(&mut geometry, special, stack, version, source, diagnostics)?;
    let player = special.kind == "player_head"
        || (special.kind == "head"
            && crate::special_shapes::option(special, "kind") == Some("player"));
    let ids: Vec<_> = geometry.textures.iter().map(|slot| {
        let texture = blockscope_material::load_block_entity_texture(source, textures, &slot.path);
        if texture.is_none() && player {
            let default = crate::special_components::default_profile_texture(stack);
            if slot.path != default {
                diagnostics.special_model_issues.push("player_head profile.texture: local skin asset unavailable; deterministic vanilla default selected".into());
                return textures.load(source, &default);
            }
        }
        texture
    }).collect();
    for quad in &mut geometry.model.quads {
        let slot = usize::from(quad.texture);
        quad.texture = ids[slot].unwrap_or(blockscope_mesh::NO_TEXTURE);
        quad.tint = geometry.textures[slot].tint;
        quad.shade = false;
        quad.cullface = None;
    }
    Ok(Some(GeometryModel {
        quads: geometry.model.quads,
        display: special.display.clone(),
        gui_light: special.gui_light,
        kind: ItemMeshKind::Special,
        baked_gui_3d: special.baked_gui_3d,
        // Placement operates on model pixels; the node matrix uses blocks.
        transformation: Transform::scale([16.0; 3])
            .then(placement)
            .then(Transform::scale([1.0 / 16.0; 3]))
            .then(special.transformation),
    }))
}

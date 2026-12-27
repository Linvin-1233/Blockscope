use crate::{EntityVariant, ModelFamily, ResolvedPose, VariantModel};
use blockscope_scene::Entity;
use serde::Deserialize;
use std::sync::{Arc, LazyLock};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Layers {
    schema_version: u32,
    families: Vec<ModelFamily>,
}

static LAYERS: LazyLock<Vec<ModelFamily>> = LazyLock::new(|| {
    [
        include_str!("../data/models/animal/historical_1_21_11_mammals.json"),
        include_str!("../data/models/animal/historical_1_21_11_mounts.json"),
        include_str!("../data/models/animal/historical_1_21_11_equipment.json"),
    ]
    .into_iter()
    .flat_map(|json| {
        let layers: Layers = serde_json::from_str(json).expect("audited 1.21.11 animal layers");
        assert_eq!(layers.schema_version, 1);
        layers.families
    })
    .collect()
});

pub(crate) fn layer(id: &str) -> &'static ModelFamily {
    LAYERS
        .iter()
        .find(|family| family.id == id)
        .expect("audited historical layer id")
}

// LegacyLayerDump gives identical pig, saddle and armadillo layers for
// 1.21.10 and 1.21.11, including each baby transform and UV atlas.
pub(crate) fn shared_layer(entity: &Entity, version: i32) -> bool {
    (4556..=4671).contains(&version)
        && matches!(entity.id.as_str(), "minecraft:pig" | "minecraft:armadillo")
}

pub(crate) const COMPANIONS_1_21_10: i32 = 4556;
pub(crate) const COMPANIONS_1_21_11: i32 = 4671;

// Both clients bake the same cat and wolf baby layers, including the
// collar and wolf armor used by their renderers.
pub(crate) fn autumn_companion_baby(entity: &Entity, version: i32, family: &str) -> bool {
    version == COMPANIONS_1_21_10
        && family.ends_with("_baby")
        && matches!(entity.id.as_str(), "minecraft:cat" | "minecraft:wolf")
}

pub(crate) fn cold_pig(species: &str, variant: &EntityVariant) -> bool {
    species == "pig" && matches!(variant.id.as_str(), "cold" | "cold_baby")
}

/// These layers are read from the supplied 1.21.11 client, independently of
/// the 26.2 species models. In particular its babies retain their old atlases
/// and per-part scales, and equipment still has separate baby meshes.
pub(crate) fn prepare(
    entity: &Entity,
    data_version: i32,
    family: &mut Arc<ModelFamily>,
    variant: &mut Arc<EntityVariant>,
    pose: &mut ResolvedPose,
) {
    if data_version != 4671
        && !shared_layer(entity, data_version)
        && !autumn_companion_baby(entity, data_version, &family.id)
    {
        return;
    }
    let species = entity.id.strip_prefix("minecraft:").unwrap_or("");
    if !matches!(
        species,
        "pig"
            | "strider"
            | "camel"
            | "horse"
            | "donkey"
            | "mule"
            | "skeleton_horse"
            | "zombie_horse"
            | "wolf"
            | "cat"
            | "fox"
            | "dolphin"
            | "armadillo"
            | "goat"
            | "mooshroom"
    ) {
        return;
    }
    let id = format!(
        "{species}{}_1_21_11",
        if family.id.contains("_baby") {
            "_baby"
        } else {
            ""
        }
    );
    let source = layer(&id);
    let family = Arc::make_mut(family);
    family.parts.clone_from(&source.parts);
    if cold_pig(species, variant) {
        // Both cold_pig layers in 1.21.10 and 1.21.11 add only a fur cuboid
        // to the standard pig body, inheriting its age-specific transform.
        let body = family
            .parts
            .iter_mut()
            .find(|part| part.name == "body")
            .expect("audited historical pig body");
        let mut fur = body.boxes[0].clone();
        fur.uv = [28.0, 32.0];
        fur.inflate = 0.5;
        body.boxes.push(fur);
    }
    family.texture_size = source.texture_size;
    family.texture_sizes.clone_from(&source.texture_sizes);
    family.translation = source.translation;
    family.source_version.clone_from(&source.source_version);
    family.notes.clone_from(&source.notes);
    // CAT/CAT_BABY bake the renderer's 0.8 root scale into the layer.
    pose.scale = 1.0;
    if let VariantModel::Parts(parts) = &mut Arc::make_mut(variant).model {
        parts.scale = 1.0;
        for path in &mut parts.textures {
            *path = texture_path(path);
        }
        for selector in &mut parts.texture_selectors {
            for path in selector.cases.values_mut() {
                *path = texture_path(path);
            }
            if let Some(path) = &mut selector.default {
                *path = texture_path(path);
            }
        }
    }
}

/// Exact older asset names from the supplied client archive. The texture atlas
/// belongs to the historical model above; removing a baby suffix is not used as
/// evidence that a modern baby mesh would fit the older texture.
fn texture_path(path: &str) -> String {
    let path = path.strip_suffix("_baby").unwrap_or(path);
    match path {
        "entity/pig/pig_temperate" => "entity/pig/temperate_pig".into(),
        "entity/pig/pig_cold" => "entity/pig/cold_pig".into(),
        "entity/pig/pig_warm" => "entity/pig/warm_pig".into(),
        "entity/fox/fox_snow" => "entity/fox/snow_fox".into(),
        "entity/fox/fox_snow_sleep" => "entity/fox/snow_fox_sleep".into(),
        "entity/armadillo/armadillo" => "entity/armadillo".into(),
        "entity/dolphin/dolphin" => "entity/dolphin".into(),
        _ => match path.strip_prefix("entity/cat/cat_") {
            Some("collar") | None => path.into(),
            Some(coat) => format!("entity/cat/{coat}"),
        },
    }
}

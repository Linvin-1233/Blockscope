use crate::{EntityVariant, ModelFamily, ResolvedPose, VariantModel};
use blockscope_scene::Entity;
use serde::Deserialize;
use std::sync::{Arc, LazyLock};

const FARM_VARIANTS_1_21_5: i32 = 4325;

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
        include_str!("../data/models/animal/historical_1_21_farm.json"),
    ]
    .into_iter()
    .flat_map(|json| {
        let layers: Layers = serde_json::from_str(json).expect("audited 1.21 animal layers");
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

pub(crate) fn shared_layer(entity: &Entity, version: i32) -> bool {
    match entity.id.as_str() {
        // Pig and saddle layers share their atlas and geometry from 1.21.5;
        // only the first release has different leg mirroring.
        "minecraft:pig" => (FARM_VARIANTS_1_21_5..=4671).contains(&version),
        // The historic shell needs the original rig and its built-in cube.
        "minecraft:armadillo" => (3837..=4671).contains(&version),
        _ => false,
    }
}

// Released clients with the old pig saddle atlas and sheep fur palette.
pub(crate) fn legacy_farm_release(version: i32) -> bool {
    matches!(
        version,
        3463 | 3465 | 3578 | 3698 | 3700 | 3837 | 3839 | 3953 | 3955 | 4080 | 4082 | 4189
    )
}

pub(crate) fn historical_sheep(version: i32, family: &str) -> bool {
    (FARM_VARIANTS_1_21_5..=4671).contains(&version)
        && matches!(
            family,
            "sheep_adult_sheared" | "sheep_adult_wool" | "sheep_baby" | "sheep_baby_wool"
        )
}

pub(crate) fn spring_leg_uvs(entity: &Entity, version: i32, family: &mut Arc<ModelFamily>) {
    if version != FARM_VARIANTS_1_21_5 {
        return;
    }
    let legs: &[_] = match entity.id.as_str() {
        "minecraft:pig" => &[
            "left_front_leg",
            "left_hind_leg",
            "animal_saddle_left_front_leg",
            "animal_saddle_left_hind_leg",
        ],
        "minecraft:sheep" => &["right_front_leg", "right_hind_leg"],
        _ => return,
    };
    // The 1.21.5 baked body, undercoat and saddle cuboids are unmirrored.
    for leg in &mut Arc::make_mut(family).parts {
        if legs.contains(&leg.name.as_str()) {
            for cube in &mut leg.boxes {
                cube.mirror = false;
            }
        }
    }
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

fn legacy_head_pose(
    species: &str,
    version: i32,
    family: &mut Arc<ModelFamily>,
    pose: &mut ResolvedPose,
) {
    match (species, family.id.as_str()) {
        ("chicken", "chicken_legacy" | "chicken_baby_legacy") => {
            const FACE_PARTS: [&str; 2] = ["beak", "red_thing"];
            if !family.parts.iter().any(|part| part.name == "head") {
                return;
            }
            pose.head_part = Some("head".into());
            if version == 4189 {
                // The 1.21.4 layer puts both face parts under the head; their pivots coincide.
                let parts = &mut Arc::make_mut(family).parts;
                let face: Vec<_> = parts
                    .extract_if(.., |part| FACE_PARTS.contains(&part.name.as_str()))
                    .collect();
                if let Some(head) = parts.iter_mut().find(|part| part.name == "head") {
                    head.children.extend(face);
                }
            } else {
                // Older ChickenModel.setupAnim copies the head's rotation to its siblings.
                for part in FACE_PARTS {
                    pose.part_rotations
                        .insert(part.into(), [-pose.pitch, 0.0, 0.0]);
                }
            }
        }
        ("cow" | "mooshroom", "cow_legacy")
        | ("pig", "pig_legacy")
        | ("sheep", "sheep_adult_sheared_legacy" | "sheep_adult_wool_legacy") => {
            pose.head_part = Some("head".into());
        }
        _ => {}
    }
}

/// Verified 1.21 clients retain their native atlases and per-part baby scales,
/// and equipment can use a separate baby mesh.
pub(crate) fn prepare(
    entity: &Entity,
    data_version: i32,
    family: &mut Arc<ModelFamily>,
    variant: &mut Arc<EntityVariant>,
    pose: &mut ResolvedPose,
) {
    let species = entity.id.strip_prefix("minecraft:").unwrap_or("");
    if species == "salmon" && family.id == "salmon_legacy" && (3463..4080).contains(&data_version) {
        // Through 1.21.1, SalmonRenderer translates −0.4 blocks along local Z.
        // Offset only the roots so children inherit it once, before entity yaw.
        for root in &family.parts {
            pose.part_translations
                .insert(root.name.clone(), [0.0, 0.0, -6.4]);
        }
        return;
    }
    let late_land = (3578..=4556).contains(&data_version)
        && matches!(
            (species, family.id.as_str()),
            ("fox", "fox_adult" | "fox_baby") | ("goat", "goat_adult" | "goat_baby")
        );
    let shared = shared_layer(entity, data_version);
    if data_version < FARM_VARIANTS_1_21_5 && !late_land && !shared {
        if legacy_farm_release(data_version) {
            legacy_head_pose(species, data_version, family, pose);
        }
        return;
    }
    let farm = ((FARM_VARIANTS_1_21_5..=4671).contains(&data_version)
        && matches!(species, "chicken" | "cow"))
        || (species == "sheep" && historical_sheep(data_version, &family.id));
    // Every mooshroom layer from 1.21.5 through 1.21.11 matches the baked
    // 1.21.11 layer, including the calf head pivot and the 64x64 coat atlas.
    let mooshroom = (FARM_VARIANTS_1_21_5..=4671).contains(&data_version)
        && species == "mooshroom"
        && matches!(family.id.as_str(), "mooshroom_adult" | "mooshroom_baby");
    if data_version != 4671
        && !farm
        && !mooshroom
        && !late_land
        && !shared
        && !autumn_companion_baby(entity, data_version, &family.id)
    {
        return;
    }
    if !farm
        && !mooshroom
        && !matches!(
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
        )
    {
        return;
    }
    let source = if farm {
        let name = if species == "chicken" && variant.id == "cold_baby" {
            "cold_chicken_baby"
        } else {
            &family.id
        };
        let id = format!("{name}_1_21_farm");
        let Some(source) = LAYERS.iter().find(|source| source.id == id) else {
            // A custom catalog can supply its own family for the same species.
            return;
        };
        source
    } else {
        let age = if family.id.contains("_baby") {
            "_baby"
        } else {
            ""
        };
        layer(&format!("{species}{age}_1_21_11"))
    };
    let family = Arc::make_mut(family);
    family.parts.clone_from(&source.parts);
    if cold_pig(species, variant) {
        // The cold pig layers add only a fur cuboid to the standard body,
        // inheriting its age-specific transform.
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
    if species == "chicken" && family.id == "chicken_baby" {
        // The modern chick aims its body; the historical rig has a separate head.
        pose.head_part = Some("head".into());
    }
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
        "entity/cow/mooshroom_brown" => "entity/cow/brown_mooshroom".into(),
        "entity/cow/mooshroom_red" => "entity/cow/red_mooshroom".into(),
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

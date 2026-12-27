use blockscope_entity::{EntityCatalog, ModelFamily, ResolvedModel, Tint, VariantModel};
use blockscope_nbt::{NbtCompound, NbtValue};
use blockscope_scene::Entity;

const VERSIONS: [i32; 6] = [4325, 4435, 4438, 4440, 4554, 4556];

fn entity(species: &str, fields: &[(&str, NbtValue)]) -> Entity {
    let mut data = NbtCompound::default();
    for (name, value) in fields {
        data.insert((*name).into(), value.clone());
    }
    Entity {
        id: format!("minecraft:{species}"),
        local_pos: [0.0; 3],
        rotation: [0.0; 2],
        motion: None,
        data,
    }
}

fn family(model: &ResolvedModel) -> &ModelFamily {
    let ResolvedModel::Parts { family } = model else {
        panic!("expected farm animal geometry");
    };
    family
}

#[test]
fn spring_farm_coats_use_native_adult_and_baby_atlases() {
    let catalog = EntityCatalog::builtin().unwrap();
    for version in VERSIONS {
        for (species, atlas, baby_scale, boxes) in [
            ("chicken", [64, 32], 0.5025126, [1, 1, 2]),
            ("cow", [64, 64], 0.5, [2, 2, 3]),
            ("pig", [64, 64], 0.5, [1, 1, 2]),
        ] {
            for age in [0, -1] {
                for (index, coat) in ["temperate", "warm", "cold"].into_iter().enumerate() {
                    let mut animal = entity(species, &[("Age", NbtValue::Int(age))]);
                    // The default layer also handles animals saved without a variant.
                    if index != 0 {
                        animal.data.insert(
                            "variant".into(),
                            NbtValue::String(format!("minecraft:{coat}")),
                        );
                    }
                    let resolved = catalog.resolve(&animal, version);
                    let VariantModel::Parts(parts) = &resolved.variant.model else {
                        panic!("expected coat material");
                    };
                    assert_eq!(
                        catalog.texture_path(&parts.textures[0], version),
                        format!("entity/{species}/{coat}_{species}"),
                        "{species}/{age}/{coat}/{version}"
                    );
                    assert!(!resolved.version_fallback, "{species}/{version}");
                    let model = family(&resolved.model);
                    assert_eq!(model.texture_size, atlas);
                    let body = model.parts.iter().find(|part| part.name == "body").unwrap();
                    assert_eq!(body.scale, [if age < 0 { baby_scale } else { 1.0 }; 3]);
                    assert_eq!(body.boxes.len(), boxes[index]);
                    let coat_uv = match (species, coat) {
                        ("chicken", _) => [0.0, 9.0],
                        ("cow", "cold") => [20.0, 32.0],
                        ("cow", _) => [18.0, 4.0],
                        _ => [28.0, 8.0],
                    };
                    assert_eq!(body.boxes[0].uv, coat_uv, "{species}/{coat}/{version}");
                    if species == "cow" {
                        let head = model.parts.iter().find(|part| part.name == "head").unwrap();
                        assert_eq!(head.boxes.len(), [4, 6, 2][index]);
                    }
                }
            }
        }
    }
}

#[test]
fn spring_sheep_use_separate_wool_and_undercoat_for_both_ages() {
    let catalog = EntityCatalog::builtin().unwrap();
    for version in VERSIONS {
        for age in [0, -1] {
            for (sheared, dye) in [(false, 0), (false, 14), (true, 14)] {
                let animal = entity(
                    "sheep",
                    &[
                        ("Age", NbtValue::Int(age)),
                        ("Color", NbtValue::Byte(dye)),
                        ("Sheared", NbtValue::Byte(i8::from(sheared))),
                    ],
                );
                let resolved = catalog.resolve(&animal, version);
                let VariantModel::Parts(parts) = &resolved.variant.model else {
                    panic!("expected sheep materials");
                };
                let mut textures = vec!["entity/sheep/sheep"];
                if !sheared {
                    textures.push("entity/sheep/sheep_wool");
                }
                if dye != 0 {
                    textures.push("entity/sheep/sheep_wool_undercoat");
                }
                assert_eq!(parts.textures, textures, "{age}/{sheared}/{dye}/{version}");
                assert!(!resolved.version_fallback, "{version}");
                let model = family(&resolved.model);
                assert_eq!(model.texture_size, [64, 32]);
                let leg = model
                    .parts
                    .iter()
                    .find(|part| part.name == "right_front_leg")
                    .unwrap();
                assert_eq!(leg.scale, [if age < 0 { 0.5 } else { 1.0 }; 3]);
                assert_eq!(leg.boxes[0].mirror, version != 4325);
                if !sheared {
                    assert_eq!(leg.boxes[1].inflate, 0.5);
                    assert!(!leg.boxes[1].mirror);
                }
                if textures.len() > 1 {
                    let color = if dye == 0 { "e6e6e6" } else { "84221c" };
                    assert_eq!(
                        parts.texture_tints.last(),
                        Some(&Some(Tint::Fixed {
                            color: color.into()
                        }))
                    );
                }
            }
        }
    }
}

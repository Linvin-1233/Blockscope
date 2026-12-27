use blockscope_entity::{
    EntityCatalog, ModelFamily, ModelPart, ResolvedEntity, ResolvedModel, VariantModel,
};
use blockscope_entity_mesh::{EntityQuad, PartsInput, Transform, build_parts};
use blockscope_material::{EntityMaterialKind, EntityTexture, ResolvedEntityMaterial, TextureSet};
use blockscope_mesh::Rgba;
use blockscope_nbt::{NbtCompound, NbtValue};
use blockscope_scene::Entity;
use std::collections::BTreeMap;

fn entity(species: &str, baby: bool, sheared: bool) -> Entity {
    let mut data = NbtCompound::default();
    data.insert("Age".into(), NbtValue::Int(if baby { -1 } else { 0 }));
    if sheared {
        data.insert("Sheared".into(), NbtValue::Byte(1));
    }
    Entity {
        id: format!("minecraft:{species}"),
        local_pos: [0.0; 3],
        rotation: [0.0; 2],
        motion: None,
        data,
    }
}

fn family(resolved: &ResolvedEntity) -> &ModelFamily {
    let ResolvedModel::Parts { family } = &resolved.model else {
        panic!("farm animal should have a parts model");
    };
    family
}

fn part_parents(family: &ModelFamily) -> BTreeMap<&str, Option<&str>> {
    fn visit<'a>(
        parts: &'a [ModelPart],
        parent: Option<&'a str>,
        parents: &mut BTreeMap<&'a str, Option<&'a str>>,
    ) {
        for part in parts {
            let name = part.name.as_str();
            assert!(parents.insert(name, parent).is_none(), "duplicate {name}");
            visit(&part.children, Some(name), parents);
        }
    }

    let mut parents = BTreeMap::new();
    visit(&family.parts, None, &mut parents);
    parents
}

fn retain_part_path(parts: &mut Vec<ModelPart>, name: &str) {
    parts.retain_mut(|part| {
        if part.name == name {
            part.children.clear();
            return true;
        }
        // Keep ancestors for the renderer's transform traversal, but draw only
        // the target node's own boxes.
        part.boxes.clear();
        retain_part_path(&mut part.children, name);
        !part.children.is_empty()
    });
}

fn part_quads(entity: &Entity, resolved: &ResolvedEntity, name: &str) -> Vec<EntityQuad> {
    let mut family = family(resolved).clone();
    retain_part_path(&mut family.parts, name);
    assert_eq!(family.parts.len(), 1, "{}/{name}", family.id);
    let VariantModel::Parts(parts) = &resolved.variant.model else {
        panic!("farm animal should have a parts variant");
    };
    let material = ResolvedEntityMaterial {
        entity_id: entity.id.clone(),
        variant_id: resolved.variant.id.clone(),
        kind: EntityMaterialKind::Parts,
        textures: parts
            .textures
            .iter()
            .zip(0..)
            .map(|(path, texture)| EntityTexture {
                path: path.clone(),
                texture: Some(texture),
                tint: Rgba::WHITE,
                transparent: false,
                missing: false,
                optional: false,
            })
            .collect(),
        fallback_color: Rgba::WHITE,
        known: true,
    };
    build_parts(&PartsInput {
        entity,
        state: &resolved.state,
        family: &family,
        parts,
        material: &material,
        pose: &resolved.pose,
        textures: &TextureSet::default(),
        texture_offset: 0,
        root: Transform::scale([f64::from(resolved.pose.scale); 3]),
    })
    .quads
}

#[test]
fn chicken_baby_keeps_adult_atlas_faces_at_baby_vertices() {
    assert_baby_geometry("chicken", false, -5.0, 2.0);
}

#[test]
fn legacy_chick_face_vertices_rotate_with_the_head_across_the_hierarchy_boundary() {
    let catalog = EntityCatalog::builtin().unwrap();
    let neutral = entity("chicken", true, false);
    let mut looking_down = neutral.clone();
    looking_down.rotation[1] = 38.0;
    let (sin, cos) = (-38.0_f64).to_radians().sin_cos();

    for version in [4082, 4189] {
        let neutral_model = catalog.resolve(&neutral, version);
        let pitched_model = catalog.resolve(&looking_down, version);
        for name in ["head", "beak", "red_thing", "body"] {
            let neutral_quads = part_quads(&neutral, &neutral_model, name);
            let pitched_quads = part_quads(&looking_down, &pitched_model, name);
            let context = format!("{version} chicken/{name} pitch 38");
            assert_eq!(neutral_quads.len(), 6, "{context}");
            assert_eq!(pitched_quads.len(), neutral_quads.len(), "{context}");

            for (pitched, neutral) in pitched_quads.iter().zip(neutral_quads) {
                assert_eq!(pitched.texture, neutral.texture, "{context}");
                assert_eq!(pitched.uv, neutral.uv, "{context}");
                for (point, [x, y, z]) in pitched.positions.iter().zip(neutral.positions) {
                    let expected = if name == "body" {
                        [x, y, z]
                    } else {
                        // The JAR's legacy chick head pivot is [0, 4, -2] in Y-up coordinates.
                        let dy = y - 4.0;
                        let dz = z + 2.0;
                        [x, 4.0 + dy * cos - dz * sin, -2.0 + dy * sin + dz * cos]
                    };
                    for (actual, coordinate) in point.iter().zip(expected) {
                        assert!(
                            (actual - coordinate).abs() < 1e-5,
                            "{context}: {point:?} != {expected:?}"
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn cow_baby_keeps_adult_atlas_faces_at_baby_vertices() {
    assert_baby_geometry("cow", false, -10.0, 4.0);
    assert_baby_geometry("mooshroom", false, -10.0, 4.0);
}

#[test]
fn pig_baby_keeps_adult_atlas_faces_at_baby_vertices() {
    assert_baby_geometry("pig", false, -4.0, 4.0);
}

#[test]
fn woolly_sheep_baby_keeps_adult_atlas_faces_at_baby_vertices() {
    assert_baby_geometry("sheep", false, -8.0, 4.0);
}

#[test]
fn sheared_sheep_baby_keeps_adult_atlas_faces_at_baby_vertices() {
    assert_baby_geometry("sheep", true, -8.0, 4.0);
}

fn assert_baby_geometry(species: &str, sheared: bool, head_dy: f64, head_dz: f64) {
    let catalog = EntityCatalog::builtin().unwrap();
    let adult = entity(species, false, sheared);
    let baby = entity(species, true, sheared);
    // The audited adult boxes provide the original cube UVs. The JAR's
    // AgeableListModel (later BabyModelTransform) transforms the vertices.
    let adult_model = catalog.resolve(&adult, 3465);
    let adult_parents = part_parents(family(&adult_model));
    for (release, version) in catalog.versions() {
        if !(3463..=4189).contains(version) {
            continue;
        }
        let baby_model = catalog.resolve(&baby, *version);
        assert!(
            family(&baby_model).id.ends_with("_legacy"),
            "{release} {species}"
        );
        let baby_parents = part_parents(family(&baby_model));
        if species == "chicken" {
            // 1.21.3 and earlier bake eight siblings. In 1.21.4 both ages
            // nest the beak and wattle under the head, with the same atlas.
            let face_parent = (*version == 4189).then_some("head");
            let expected = BTreeMap::from([
                ("beak", face_parent),
                ("body", None),
                ("head", None),
                ("left_leg", None),
                ("left_wing", None),
                ("red_thing", face_parent),
                ("right_leg", None),
                ("right_wing", None),
            ]);
            let current_adult = catalog.resolve(&adult, *version);
            assert_eq!(
                part_parents(family(&current_adult)),
                expected,
                "{release} adult chicken"
            );
            assert_eq!(baby_parents, expected, "{release} baby chicken");
        }
        assert_eq!(
            baby_parents.keys().collect::<Vec<_>>(),
            adult_parents.keys().collect::<Vec<_>>(),
            "{release} {species} parts"
        );
        for part in &family(&adult_model).parts {
            let name = part.name.as_str();
            let adult_quads = part_quads(&adult, &adult_model, name);
            let baby_quads = part_quads(&baby, &baby_model, name);
            let context = format!("{release} {species}/{name}, sheared={sheared}");
            assert_eq!(adult_quads.len(), part.boxes.len() * 6, "{context}");
            assert_eq!(baby_quads.len(), adult_quads.len(), "{context}");
            for (baby, adult) in baby_quads.iter().zip(adult_quads) {
                assert_eq!(baby.texture, adult.texture, "{context}");
                for (point, [x, y, z]) in baby.positions.iter().zip(adult.positions) {
                    let expected = if matches!(name, "head" | "beak" | "red_thing") {
                        [x, y + head_dy, z + head_dz]
                    } else {
                        [x * 0.5, y * 0.5, z * 0.5]
                    };
                    for (actual, coordinate) in point.iter().zip(expected) {
                        assert!(
                            (actual - coordinate).abs() < 1e-5,
                            "{context}: {point:?} != {expected:?}"
                        );
                    }
                }
                assert_eq!(baby.uv, adult.uv, "{context}");
            }
        }
    }
}

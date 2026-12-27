use blockscope_entity::{EntityCatalog, ModelPart, ResolvedModel, VariantModel};
use blockscope_entity_mesh::{PartsInput, Transform, build_parts};
use blockscope_material::{EntityMaterialKind, ResolvedEntityMaterial, TextureSet};
use blockscope_mesh::Rgba;
use blockscope_nbt::{NbtCompound, NbtList, NbtTagType, NbtValue};
use blockscope_scene::Entity;

fn equipped_zombie(id: &str, baby: bool, version: i32) -> Entity {
    let chestplate = NbtValue::Compound(NbtCompound {
        entries: [
            (
                "id".into(),
                NbtValue::String("minecraft:iron_chestplate".into()),
            ),
            ("Count".into(), NbtValue::Byte(1)),
            ("count".into(), NbtValue::Int(1)),
        ]
        .into(),
    });
    let mut data = NbtCompound::default();
    data.insert("IsBaby".into(), NbtValue::Byte(i8::from(baby)));
    if version < 4325 {
        let empty = || NbtValue::Compound(NbtCompound::default());
        data.insert(
            "ArmorItems".into(),
            NbtValue::List(NbtList::new(
                NbtTagType::Compound,
                vec![empty(), empty(), chestplate, empty()],
            )),
        );
    } else {
        data.insert(
            "equipment".into(),
            NbtValue::Compound(NbtCompound {
                entries: [("chest".into(), chestplate)].into(),
            }),
        );
    }
    Entity {
        id: format!("minecraft:{id}"),
        local_pos: [0.0; 3],
        rotation: [0.0; 2],
        motion: None,
        data,
    }
}

fn isolate_cuboid(parts: &mut [ModelPart], name: &str) {
    for part in parts {
        if part.name == name {
            // For drowned the first cuboid is skin, followed by the outer coat.
            part.boxes.truncate(1);
        } else {
            part.boxes.clear();
        }
        isolate_cuboid(&mut part.children, name);
    }
}

fn arm_axis(input: &PartsInput<'_>, name: &str) -> [f64; 3] {
    // Keep all parent transforms and the resolved pose, but emit only the
    // named cuboid so the end-face centers can be measured independently.
    let mut family = input.family.clone();
    isolate_cuboid(&mut family.parts, name);
    let mesh = build_parts(&PartsInput {
        family: &family,
        ..*input
    });
    assert_eq!(mesh.quads.len(), 6, "{name}");
    let mut ends: Vec<_> = mesh
        .quads
        .iter()
        .filter(|face| face.normal[2].abs() > 0.95)
        .map(|face| {
            std::array::from_fn::<_, 3, _>(|axis| {
                face.positions
                    .iter()
                    .map(|vertex| vertex[axis])
                    .sum::<f64>()
                    / 4.0
            })
        })
        .collect();
    ends.sort_by(|a, b| a[2].total_cmp(&b[2]));
    let [wrist, shoulder] = ends[..] else {
        panic!("{name}: expected forward and rear end faces, got {ends:?}");
    };
    assert!(
        wrist[0].abs() < shoulder[0].abs(),
        "{} family={}, {name}: wrist {} must be closer to center than shoulder {}",
        input.entity.id,
        input.family.id,
        wrist[0].abs(),
        shoulder[0].abs()
    );
    let delta = std::array::from_fn::<_, 3, _>(|axis| wrist[axis] - shoulder[axis]);
    let length = delta.iter().map(|axis| axis * axis).sum::<f64>().sqrt();
    delta.map(|axis| axis / length)
}

#[test]
fn zombie_wrist_mesh_points_inward_and_chestplate_sleeves_follow() {
    let catalog = EntityCatalog::builtin().unwrap();
    for version in [3578, 3955, 4080, 4554, 4556, 4671, 3463, 3465] {
        for id in ["zombie", "husk", "drowned"] {
            for baby in [false, true] {
                let entity = equipped_zombie(id, baby, version);
                let resolved = catalog.resolve(&entity, version);
                let ResolvedModel::Parts { family } = &resolved.model else {
                    panic!("expected parts model");
                };
                let VariantModel::Parts(parts) = &resolved.variant.model else {
                    panic!("expected parts variant");
                };
                let input = PartsInput {
                    entity: &entity,
                    state: &resolved.state,
                    family,
                    parts,
                    material: &ResolvedEntityMaterial {
                        entity_id: entity.id.clone(),
                        variant_id: resolved.variant.id.clone(),
                        kind: EntityMaterialKind::Parts,
                        textures: vec![],
                        fallback_color: Rgba::new(255, 255, 255, 255),
                        known: true,
                    },
                    pose: &resolved.pose,
                    textures: &TextureSet::default(),
                    texture_offset: 0,
                    root: Transform::scale([f64::from(resolved.pose.scale); 3]),
                };
                for name in ["right_arm", "left_arm"] {
                    let skin = arm_axis(&input, name);
                    let sleeve = arm_axis(&input, &format!("armor_chest_0_{name}"));
                    assert!(
                        skin.iter()
                            .zip(sleeve)
                            .all(|(body, armor)| (body - armor).abs() < 1e-6),
                        "{id} {version} baby={baby} {name}: {skin:?} vs {sleeve:?}"
                    );
                }
            }
        }
    }
}

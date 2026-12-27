use blockscope_entity::{EntityCatalog, ResolvedModel, VariantModel};
use blockscope_nbt::NbtValue;
use blockscope_scene::Entity;

fn entity(id: &str, rotation: [f32; 2]) -> Entity {
    Entity {
        id: format!("minecraft:{id}"),
        local_pos: [0.0; 3],
        rotation,
        motion: None,
        data: Default::default(),
    }
}

#[test]
fn split_potions_select_the_saved_item_renderer_from_1_21_5() {
    let catalog = EntityCatalog::builtin().unwrap();
    for id in ["splash_potion", "lingering_potion"] {
        let mut potion = entity(id, [90.0, 30.0]);
        let saved = NbtValue::Compound(Default::default());
        potion.data.insert("Item".into(), saved.clone());
        assert!(catalog.resolve(&potion, 4189).version_fallback);

        for version in [4325, 4435, 4438, 4440, 4554, 4556, 4671] {
            let resolved = catalog.resolve(&potion, version);
            assert!(!resolved.version_fallback, "{id} at {version}");
            assert!(!resolved.variant_fallback, "{id} at {version}");
            let VariantModel::Item(item) = &resolved.variant.model else {
                panic!("{id} at {version} must use the Item renderer");
            };
            assert_eq!(item.stack.get(&potion.data), Some(&saved));
            assert_eq!(item.transform.scale, [1.0; 3]);
        }
    }
}

#[test]
fn pale_oak_boats_use_native_hull_and_atlas_from_1_21_2() {
    let catalog = EntityCatalog::builtin().unwrap();
    for (id, family_id, height) in [
        ("pale_oak_boat", "boat", 64),
        ("pale_oak_chest_boat", "chest_boat", 128),
    ] {
        let boat = entity(id, [90.0, 0.0]);
        assert!(catalog.resolve(&boat, 3955).version_fallback);

        for version in [4080, 4082] {
            let resolved = catalog.resolve(&boat, version);
            assert!(!resolved.version_fallback, "{id} at {version}");
            assert!(!resolved.variant_fallback, "{id} at {version}");
            let ResolvedModel::Parts { family } = &resolved.model else {
                panic!("{id} at {version} must select the baked boat model");
            };
            assert_eq!(family.id, family_id);
            assert_eq!(family.texture_size, [128, height]);
            let VariantModel::Parts(parts) = &resolved.variant.model else {
                panic!("{id} at {version} must bind the hull texture");
            };
            assert_eq!(parts.textures, [format!("entity/{family_id}/pale_oak")]);
            assert_eq!(resolved.pose.yaw, 90.0);
        }
    }
}

#[test]
fn static_boats_and_rafts_render_paddles_at_zero_rowing_time() {
    let catalog = EntityCatalog::builtin().unwrap();
    for (id, version, wood, family_id) in [
        ("boat", 3463, Some("cherry"), "boat"),
        ("chest_boat", 3465, Some("dark_oak"), "chest_boat"),
        ("boat", 3465, Some("bamboo"), "raft_legacy"),
        ("chest_boat", 3465, Some("bamboo"), "chest_raft_legacy"),
        ("boat", 3578, Some("bamboo"), "raft"),
        ("chest_boat", 3955, Some("bamboo"), "chest_raft"),
        ("pale_oak_boat", 4080, None, "boat"),
        ("pale_oak_chest_boat", 4082, None, "chest_boat"),
        ("pale_oak_boat", 4189, None, "boat"),
        ("pale_oak_chest_boat", 4189, None, "chest_boat"),
        ("bamboo_raft", 4671, None, "raft"),
        ("bamboo_chest_raft", 4903, None, "chest_raft"),
        ("poplar_boat", 5023, None, "boat"),
        ("poplar_chest_boat", 5023, None, "chest_boat"),
    ] {
        let mut boat = entity(id, [30.0, 0.0]);
        if let Some(wood) = wood {
            boat.data
                .insert("Type".into(), NbtValue::String(wood.into()));
        }
        let resolved = catalog.resolve(&boat, version);
        assert!(!resolved.version_fallback, "{id} at {version}");
        let ResolvedModel::Parts { family } = &resolved.model else {
            panic!("{id} at {version} must select the baked watercraft model");
        };
        assert_eq!(family.id, family_id);
        for (paddle, expected_yaw) in [("left_paddle", 37.8653), ("right_paddle", 142.1347)] {
            let rotation = resolved.pose.part_rotations.get(paddle).unwrap_or_else(|| {
                panic!("{id}/{family_id} at {version} uses the unposed {paddle}")
            });
            assert!((rotation[0] - 37.5).abs() < 0.0001);
            assert!((rotation[1] - expected_yaw).abs() < 0.0001);
            assert!((rotation[2] + 11.25).abs() < 0.0001);
        }
    }
}

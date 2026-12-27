use blockscope_entity::{EntityCatalog, VariantModel};
use blockscope_nbt::{NbtCompound, NbtValue};
use blockscope_scene::Entity;
use std::collections::BTreeSet;

fn entity(id: &str) -> Entity {
    Entity {
        id: id.to_string(),
        local_pos: [0.0; 3],
        rotation: [0.0; 2],
        motion: None,
        data: NbtCompound::default(),
    }
}

#[test]
fn declared_26_x_windows_share_empty_input_rendering_not_all_saved_state_support() {
    let catalog = EntityCatalog::builtin().unwrap();
    let ids = catalog
        .entity_types()
        .filter(|entry| entry.versions.contains(4903))
        .map(|entry| entry.id.clone())
        .collect::<BTreeSet<_>>();
    assert!(ids.len() >= 157, "expected the full 26.2 non-player set");

    for id in ids {
        let entity = entity(&id);
        let current = catalog.resolve(&entity, 4903);
        assert!(!current.version_fallback, "{id} at 26.2");
        for version in [4786, 5023] {
            let resolved = catalog.resolve(&entity, version);
            assert!(!resolved.version_fallback, "{id} at {version}");
            assert_eq!(
                resolved.entity_type, current.entity_type,
                "{id} at {version}"
            );
            assert_eq!(resolved.variant, current.variant, "{id} at {version}");
            assert_eq!(resolved.model, current.model, "{id} at {version}");
            assert_eq!(resolved.pose, current.pose, "{id} at {version}");
            assert_eq!(resolved.state, current.state, "{id} at {version}");
            assert_eq!(resolved.dimensions, current.dimensions, "{id} at {version}");
            assert_eq!(resolved.known, current.known, "{id} at {version}");
            assert_eq!(
                resolved.variant_fallback, current.variant_fallback,
                "{id} at {version}"
            );
            assert_eq!(
                resolved.profile_fallback, current.profile_fallback,
                "{id} at {version}"
            );
            // Empty-input rendering parity does not approve version-specific
            // NBT consumption; the arrow witness below checks that boundary.
        }
    }
}

#[test]
fn only_released_26_x_arrows_use_the_saved_pickup_color() {
    let catalog = EntityCatalog::builtin().unwrap();
    let mut contents = NbtCompound::default();
    contents.insert("custom_color".into(), NbtValue::Int(16711680));
    let mut components = NbtCompound::default();
    components.insert(
        "minecraft:potion_contents".into(),
        NbtValue::Compound(contents),
    );
    let mut item = NbtCompound::default();
    item.insert(
        "id".into(),
        NbtValue::String("minecraft:tipped_arrow".into()),
    );
    item.insert("count".into(), NbtValue::Int(1));
    item.insert("components".into(), NbtValue::Compound(components));
    let mut arrow = entity("minecraft:arrow");
    arrow.data.insert("item".into(), NbtValue::Compound(item));

    for version in [4785, 4786, 4787, 4788, 4790, 4903, 5023, 5024] {
        let resolved = catalog.resolve(&arrow, version);
        let VariantModel::Parts(parts) = &resolved.variant.model else {
            panic!("arrow parts required");
        };
        let inspected = matches!(version, 4786 | 4788 | 4790 | 4903 | 5023);
        assert_eq!(resolved.code_paths.contains("item"), inspected, "{version}");
        assert_eq!(
            parts.textures[0],
            if inspected {
                "entity/projectiles/arrow_tipped"
            } else {
                "entity/projectiles/arrow"
            },
            "{version}"
        );
    }
}

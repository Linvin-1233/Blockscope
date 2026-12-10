use blockscope_material::{AssetSource, EntityMaterialKind, EntityMaterialSet};
use blockscope_nbt::{NbtCompound, NbtValue};
use blockscope_scene::Entity;

fn painting(field: &str, motive: &str) -> Entity {
    let mut data = NbtCompound::default();
    data.insert(
        field.into(),
        NbtValue::String(format!("minecraft:{motive}")),
    );
    Entity {
        id: "minecraft:painting".into(),
        local_pos: [0.0; 3],
        rotation: [0.0; 2],
        motion: None,
        data,
    }
}

#[test]
fn legacy_paintings_keep_their_actual_dimensions_and_texture() {
    let set = EntityMaterialSet::open(AssetSource::new()).unwrap();
    for (motive, width, height) in [
        ("donkey_kong", 4, 3),
        ("pointer", 4, 4),
        ("fighters", 4, 2),
        ("pool", 2, 1),
        ("wither", 2, 2),
        ("earth", 2, 2),
    ] {
        for field in ["Motive", "variant"] {
            let material = set.resolve(&painting(field, motive), 3465);
            assert_eq!(
                material.kind,
                EntityMaterialKind::Painting { width, height },
                "{motive}"
            );
            assert_eq!(material.textures[0].path, format!("painting/{motive}"));
            assert_eq!(material.textures[1].path, "painting/back");
        }
    }
}

#[test]
fn newer_paintings_use_versioned_inventory() {
    let set = EntityMaterialSet::open(AssetSource::new()).unwrap();
    for (version, motive, width, height) in [
        (4189, "unpacked", 4, 4),
        (4671, "dennis", 3, 3),
        (4903, "backyard", 3, 4),
    ] {
        let material = set.resolve(&painting("variant", motive), version);
        assert_eq!(
            material.kind,
            EntityMaterialKind::Painting { width, height },
            "{version}/{motive}"
        );
        assert_eq!(material.textures[0].path, format!("painting/{motive}"));
    }
    let old = set.resolve(&painting("variant", "backyard"), 3465);
    assert_eq!(old.textures[0].path, "painting/kebab");
}

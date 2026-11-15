use blockscope_entity::{EntityCatalog, ResolvedEntity};
use blockscope_nbt::NbtCompound;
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
fn versions_26_1_and_26_3_resolve_like_26_2() {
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
            let resolved: ResolvedEntity = catalog.resolve(&entity, version);
            assert!(!resolved.version_fallback, "{id} at {version}");
            assert_eq!(resolved, current, "{id} differs at {version}");
        }
    }
}

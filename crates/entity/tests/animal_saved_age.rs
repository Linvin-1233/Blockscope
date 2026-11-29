use blockscope_entity::{EntityCatalog, ResolvedModel};
use blockscope_nbt::{NbtCompound, NbtValue};
use blockscope_scene::Entity;

#[test]
fn saved_negative_age_selects_registered_animal_baby_geometry() {
    // Load just this module so unrelated in-progress registrations cannot mask
    // whether its real saved-data fields select the intended model.
    let catalog = EntityCatalog::from_json(
        include_str!("../data/versions.json"),
        &[include_str!("../data/entities/animal.json")],
        &[
            include_str!("../data/models/animal/cow.json"),
            include_str!("../data/models/animal/pig.json"),
            include_str!("../data/models/animal/chicken.json"),
            include_str!("../data/models/animal/sheep.json"),
            include_str!("../data/models/animal/horse.json"),
            include_str!("../data/models/legacy_1_20/sheep_legacy.json"),
            include_str!("../data/models/legacy_1_20/horse_legacy.json"),
        ],
    )
    .unwrap();
    for (id, baby, adult) in [
        ("cow", "cow_baby", "cow_adult"),
        ("pig", "pig_baby", "pig_adult"),
        ("chicken", "chicken_baby", "chicken_adult"),
        ("sheep", "sheep_baby_wool", "sheep_adult_wool"),
        ("horse", "horse_baby", "horse_adult"),
    ] {
        for age in [-24000, -1, 0, 100] {
            let mut data = NbtCompound::default();
            data.insert("Age".to_string(), NbtValue::Int(age));
            let entity = Entity {
                id: format!("minecraft:{id}"),
                local_pos: [0.0; 3],
                rotation: [0.0; 2],
                motion: None,
                data,
            };
            let resolved = catalog.resolve(&entity, 4903);
            let ResolvedModel::Parts { family } = resolved.model else {
                panic!("parts required")
            };
            assert_eq!(
                family.id,
                if age < 0 { baby } else { adult },
                "{id}: Age={age}"
            );
        }
    }
}

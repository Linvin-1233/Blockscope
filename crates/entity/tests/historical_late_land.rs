use blockscope_entity::{EntityCatalog, ResolvedEntity, ResolvedModel, VariantModel};
use blockscope_nbt::{NbtCompound, NbtValue};
use blockscope_scene::Entity;

const RELEASES: [i32; 17] = [
    3578, 3698, 3700, 3837, 3839, 3953, 3955, 4080, 4082, 4189, 4325, 4435, 4438, 4440, 4554,
    4556, 4671,
];

fn resolve(
    catalog: &EntityCatalog,
    species: &str,
    version: i32,
    age: i32,
    fields: &[(&str, NbtValue)],
) -> ResolvedEntity {
    let mut data = NbtCompound::default();
    for (name, value) in fields {
        data.insert((*name).into(), value.clone());
    }
    data.insert("Age".into(), NbtValue::Int(age));
    catalog.resolve(
        &Entity {
            id: format!("minecraft:{species}"),
            local_pos: [0.0; 3],
            rotation: [0.0; 2],
            motion: None,
            data,
        },
        version,
    )
}

#[test]
fn historical_land_animals_resolve_native_atlases_for_both_ages() {
    let catalog = EntityCatalog::builtin().unwrap();
    for version in RELEASES.into_iter().take(16) {
        for (species, first, atlas, texture) in [
            ("armadillo", 3837, [64, 64], "entity/armadillo"),
            ("fox", 3578, [48, 32], "entity/fox/fox"),
            ("goat", 3578, [64, 64], "entity/goat/goat"),
            ("ocelot", 3578, [64, 32], "entity/cat/ocelot"),
            ("panda", 3578, [64, 64], "entity/panda/panda"),
        ] {
            if version < first {
                continue;
            }
            for age in [0, -24000] {
                let result = resolve(&catalog, species, version, age, &[]);
                let case = format!("{species}/{version}/{age}");
                assert!(!result.version_fallback, "{case}");
                assert!(!result.variant_fallback, "{case}");
                let ResolvedModel::Parts { family } = &result.model else {
                    panic!("{case}: missing model parts");
                };
                assert_eq!(family.texture_size, atlas, "{case}");
                let VariantModel::Parts(parts) = &result.variant.model else {
                    panic!("{case}: missing texture slots");
                };
                assert_eq!(
                    catalog.texture_path(&parts.textures[0], version),
                    texture,
                    "{case}"
                );
            }
        }
    }
}

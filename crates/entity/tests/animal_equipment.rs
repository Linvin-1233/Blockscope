use blockscope_entity::{EntityCatalog, ModelFamily, ResolvedEntity, ResolvedModel, VariantModel};
use blockscope_nbt::{NbtCompound, NbtValue};
use blockscope_scene::Entity;

#[path = "animal_equipment/held_items.rs"]
mod held_items;
#[path = "animal_equipment/historical.rs"]
mod historical;
#[path = "animal_equipment/modern.rs"]
mod modern;

fn compound(fields: &[(&str, NbtValue)]) -> NbtValue {
    NbtValue::Compound(NbtCompound {
        entries: fields
            .iter()
            .map(|(key, value)| ((*key).into(), value.clone()))
            .collect(),
    })
}
fn stack(id: &str, count: i32, modern: bool) -> NbtValue {
    compound(&[
        ("id", NbtValue::String(format!("minecraft:{id}"))),
        (
            if modern { "count" } else { "Count" },
            if modern {
                NbtValue::Int(count)
            } else {
                NbtValue::Byte(count as i8)
            },
        ),
    ])
}
fn resolve(id: &str, age: i32, version: i32, fields: &[(&str, NbtValue)]) -> ResolvedEntity {
    let mut data = NbtCompound::default();
    data.insert("Age".into(), NbtValue::Int(age));
    for (key, value) in fields {
        data.insert((*key).into(), value.clone());
    }
    EntityCatalog::builtin().unwrap().resolve(
        &Entity {
            id: format!("minecraft:{id}"),
            local_pos: [0.0; 3],
            rotation: [0.0; 2],
            motion: None,
            data,
        },
        version,
    )
}
fn family(entity: &ResolvedEntity) -> &ModelFamily {
    let ResolvedModel::Parts { family } = &entity.model else {
        panic!("parts required")
    };
    family
}
fn textures(entity: &ResolvedEntity) -> &[String] {
    let VariantModel::Parts(parts) = &entity.variant.model else {
        panic!("parts required")
    };
    &parts.textures
}

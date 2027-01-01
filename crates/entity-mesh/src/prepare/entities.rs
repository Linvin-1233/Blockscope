use blockscope_nbt::{NbtTagType, NbtValue};
use blockscope_scene::{Entity, Scene};
use std::collections::HashSet;

pub(crate) fn all(scene: &Scene) -> impl DoubleEndedIterator<Item = (&Entity, i32)> {
    scene.regions.iter().flat_map(|region| {
        let version = crate::block_entity::version(scene, region);
        region.entities.iter().map(move |entity| (entity, version))
    })
}

// Only the built-in catalog is independent of root placement tags. Never
// project custom catalog paths, nested tags, or the records used for meshing.
pub(super) fn distinct<'a>(
    records: impl Iterator<Item = (&'a Entity, i32)>,
) -> impl Iterator<Item = (&'a Entity, i32)> {
    let mut seen = HashSet::new();
    let mut remaining = 1024 * 1024;
    let mut key = Vec::new();
    records.filter(move |&(entity, version)| {
        // This is a bounded accelerator, not an input limit. Large or diverse
        // records take the ordinary path in the supplied traversal order.
        key.clear();
        key.push(Field::String(&entity.id));
        key.push(Field::Int(version));
        key.extend(entity.rotation.map(|v| Field::Float(v.to_bits())));
        if let Some(motion) = entity.motion {
            key.extend(motion.map(|v| Field::Double(v.to_bits())));
        }
        for (name, value) in &entity.data.entries {
            if matches!(name.as_str(), "Pos" | "TileX" | "TileY" | "TileZ" | "UUID") {
                continue;
            }
            key.push(Field::Name(name));
            if !append(value, &mut key) {
                return true;
            }
        }
        if seen.contains(&key) {
            return false;
        }
        let bytes = key.capacity() * size_of::<Field>();
        if bytes <= remaining {
            remaining -= bytes;
            seen.insert(std::mem::take(&mut key));
        }
        true
    })
}

// Borrow payloads rather than copying NBT. Lengths delimit nested containers;
// float bits distinguish signed zero, which can select a different item key.
#[derive(PartialEq, Eq, Hash)]
enum Field<'a> {
    Name(&'a str),
    Byte(i8),
    Short(i16),
    Int(i32),
    Long(i64),
    Float(u32),
    Double(u64),
    Bytes(&'a [u8]),
    String(&'a str),
    List(NbtTagType, usize),
    Compound(usize),
    Ints(&'a [i32]),
    Longs(&'a [i64]),
    Repeated(&'a [i64], usize),
}

fn append<'a>(value: &'a NbtValue, key: &mut Vec<Field<'a>>) -> bool {
    // Bound scratch space for a single nested record independently of the cache.
    if size_of_val(key.as_slice()) >= 64 * 1024 {
        return false;
    }
    let field = match value {
        NbtValue::Byte(v) => Field::Byte(*v),
        NbtValue::Short(v) => Field::Short(*v),
        NbtValue::Int(v) => Field::Int(*v),
        NbtValue::Long(v) => Field::Long(*v),
        NbtValue::Float(v) => Field::Float(v.to_bits()),
        NbtValue::Double(v) => Field::Double(v.to_bits()),
        NbtValue::ByteArray(v) => Field::Bytes(v),
        NbtValue::String(v) => Field::String(v),
        NbtValue::List(list) => {
            key.push(Field::List(list.element_type, list.values.len()));
            return list.values.iter().all(|v| append(v, key));
        }
        NbtValue::Compound(data) => {
            key.push(Field::Compound(data.len()));
            return data.entries.iter().all(|(name, v)| {
                key.push(Field::Name(name));
                append(v, key)
            });
        }
        NbtValue::IntArray(v) => Field::Ints(v),
        NbtValue::LongArray(v) => Field::Longs(v),
        NbtValue::RepeatedLongArray(v, n) => Field::Repeated(v, *n),
    };
    key.push(field);
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{EntityContentOptions, EntityMeshLimits, prepare::prepare_resources};
    use blockscope_material::AssetSource;
    use blockscope_nbt::NbtCompound;
    use blockscope_scene::{BlockStateKey, PackedIndices, Region, SceneMetadata};

    fn frame(x: i32, pos: f32) -> Entity {
        let components = NbtCompound {
            entries: [("Pos".into(), NbtValue::Float(pos))].into(),
        };
        let stack = NbtCompound {
            entries: [
                ("id".into(), NbtValue::String("minecraft:diamond".into())),
                ("components".into(), NbtValue::Compound(components)),
            ]
            .into(),
        };
        Entity {
            id: "minecraft:item_frame".into(),
            local_pos: [f64::from(x), 0.0, 0.0],
            rotation: [0.0; 2],
            motion: None,
            data: NbtCompound {
                entries: [
                    ("Item".into(), NbtValue::Compound(stack)),
                    ("TileX".into(), NbtValue::Int(x)),
                ]
                .into(),
            },
        }
    }

    #[test]
    fn repeated_placements_keep_nested_component_bits_versions_and_record_limits() {
        let region = |data_version, entities| Region {
            name: format!("v{data_version}"),
            origin: [0; 3],
            size: [1; 3],
            data_version,
            palette: vec![BlockStateKey::simple("minecraft:air")],
            states: PackedIndices::new(1, vec![0], 1).unwrap(),
            block_entities: vec![],
            entities,
            pending_block_tick_count: 0,
            pending_fluid_tick_count: 0,
        };
        let scene = Scene::new(
            SceneMetadata {
                minecraft_data_version: 4189,
                ..Default::default()
            },
            vec![
                region(0, vec![frame(1, 0.0), frame(2, 0.0), frame(3, -0.0)]),
                region(3700, vec![frame(4, 0.0)]),
            ],
            vec![],
        )
        .unwrap();
        let source = AssetSource::new();
        let prepare = |max_entities| {
            prepare_resources(
                &scene,
                &source,
                None,
                &EntityMeshLimits {
                    max_entities,
                    ..Default::default()
                },
                EntityContentOptions::default(),
                u64::MAX,
                1,
            )
        };
        assert_eq!(distinct(all(&scene)).count(), 3);
        assert_eq!(prepare(3).err().unwrap().code, "ENTITY_MESH_LIMIT");
        let resources = prepare(4).unwrap().0.unwrap();
        assert_eq!(resources.items.diagnostics().items_loaded, 3);
        assert_eq!(resources.items.diagnostics().unknown_items, 3);
        for (entity, version) in all(&scene) {
            assert!(resources.entities.resolve(entity, version).is_some());
        }
    }
}

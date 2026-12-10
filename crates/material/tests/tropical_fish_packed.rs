use blockscope_material::{AssetSource, EntityMaterialSet};
use blockscope_mesh::Rgba;
use blockscope_nbt::{NbtCompound, NbtValue};
use blockscope_scene::Entity;

const COLORS: [u32; 16] = [
    0xf9fffe, 0xf9801d, 0xc74ebd, 0x3ab3da, 0xfed83d, 0x80c71f, 0xf38baa, 0x474f52, 0x9d9d97,
    0x169c9c, 0x8932b8, 0x3c44aa, 0x835432, 0x5e7c16, 0xb02e26, 0x1d1d21,
];

fn fish(packed: i32) -> Entity {
    let mut data = NbtCompound::default();
    data.insert("Variant".into(), NbtValue::Int(packed));
    Entity {
        id: "minecraft:tropical_fish".into(),
        local_pos: [0.0; 3],
        rotation: [0.0; 2],
        motion: None,
        data,
    }
}

fn rgb(value: u32) -> Rgba {
    Rgba::rgb((value >> 16) as u8, (value >> 8) as u8, value as u8)
}

#[test]
fn every_packed_fish_combination_selects_shape_pattern_and_two_independent_colors() {
    let set = EntityMaterialSet::open(AssetSource::new()).unwrap();
    let catalog = blockscope_entity::EntityCatalog::builtin().unwrap();
    for data_version in [3465, 4671, 4903] {
        for size in 0..2 {
            let base = if size == 0 { "a" } else { "b" };
            let family = if size == 0 { "small" } else { "large" };
            for pattern in 0..6 {
                for body in 0..16 {
                    for overlay in 0..16 {
                        let packed = size | pattern << 8 | body << 16 | overlay << 24;
                        let entity = fish(packed);
                        let resolved = catalog.resolve(&entity, data_version);
                        let blockscope_entity::ResolvedModel::Parts { family: actual } =
                            resolved.model
                        else {
                            panic!("expected fish parts")
                        };
                        assert_eq!(
                            actual.id,
                            format!("tropical_fish_{family}"),
                            "{data_version}: {packed}"
                        );
                        assert!(!resolved.variant_fallback);
                        let material = set.resolve(&entity, data_version);
                        assert_eq!(
                            material.textures[0].path,
                            format!("entity/fish/tropical_{base}")
                        );
                        assert_eq!(
                            material.textures[1].path,
                            format!("entity/fish/tropical_{base}_pattern_{}", pattern + 1)
                        );
                        assert_eq!(
                            material.textures[0].tint,
                            rgb(COLORS[body as usize]),
                            "body {packed}"
                        );
                        assert_eq!(
                            material.textures[1].tint,
                            rgb(COLORS[overlay as usize]),
                            "pattern {packed}"
                        );
                    }
                }
            }
        }
    }
}

use blockscope_entity::{EntityCatalog, VariantModel};
use blockscope_entity_mesh::{EntityMeshInputs, SpecialEntityRegistry, build_entity_mesh};
use blockscope_material::{AssetSource, EntityMaterialSet};
use blockscope_mesh::decode_uv;
use blockscope_nbt::{NbtCompound, NbtValue};
use blockscope_scene::{BlockStateKey, Entity, PackedIndices, Region, Scene, SceneMetadata};
use std::fs::{self, File};

const CUSHION: &str = "minecraft:cushion";
const VERSION: i32 = 5023;

fn cushion(color: Option<NbtValue>, rotation: [f32; 2]) -> Entity {
    let mut data = NbtCompound::default();
    if let Some(color) = color {
        data.insert("color".into(), color);
    }
    Entity {
        id: CUSHION.into(),
        local_pos: [0.0; 3],
        rotation,
        motion: None,
        data,
    }
}

#[test]
fn cushion_is_only_supported_in_26_3() {
    let catalog = EntityCatalog::builtin().unwrap();
    let entity = cushion(None, [0.0; 2]);
    let result = catalog.resolve(&entity, VERSION);
    assert!(
        result.known && !result.version_fallback,
        "{CUSHION} at 26.3"
    );
    assert_eq!(result.dimensions.width, 1.0);
    assert_eq!(result.dimensions.height, 0.25);
    for version in [4903, 5022, 5024] {
        assert!(
            catalog.resolve(&entity, version).version_fallback,
            "{version}"
        );
    }
}

#[test]
fn cushion_saved_dye_name_selects_its_texture_and_defaults_to_white() {
    let catalog = EntityCatalog::builtin().unwrap();
    let colors = [
        "white",
        "orange",
        "magenta",
        "light_blue",
        "yellow",
        "lime",
        "pink",
        "gray",
        "light_gray",
        "cyan",
        "purple",
        "blue",
        "brown",
        "green",
        "red",
        "black",
    ];
    let cases = colors.map(|color| (Some(NbtValue::String(color.into())), color));
    for (saved, expected) in cases.into_iter().chain([
        (None, "white"),
        (Some(NbtValue::String("minecraft:red".into())), "white"),
        (Some(NbtValue::Int(14)), "white"),
    ]) {
        let result = catalog.resolve(&cushion(saved, [0.0; 2]), VERSION);
        assert!(!result.variant_fallback, "{expected}");
        assert_eq!(result.variant.id, expected);
        let VariantModel::Parts(parts) = &result.variant.model else {
            panic!("cushion must resolve to textured parts");
        };
        assert_eq!(
            parts.textures,
            [format!("entity/cushion/{expected}_cushion")]
        );
    }
}

#[test]
fn cushion_cutout_mesh_preserves_the_baked_height_and_cardinal_uv_orientation() {
    let assets = tempfile::tempdir().unwrap();
    let texture = assets
        .path()
        .join("assets/minecraft/textures/entity/cushion/white_cushion.png");
    fs::create_dir_all(texture.parent().unwrap()).unwrap();
    let mut encoder = png::Encoder::new(File::create(texture).unwrap(), 64, 64);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder
        .write_header()
        .unwrap()
        .write_image_data(&[255; 64 * 64 * 4])
        .unwrap();
    let mut source = AssetSource::new();
    source.add_dir(assets.path()).unwrap();
    let materials = EntityMaterialSet::open_with_catalog(source, EntityCatalog::builtin().unwrap());
    let radius = (8.0 - 0.005) / 16.0;
    let top = (4.0 - 0.005) / 16.0;
    for (yaw, corner) in [
        (-45.0, [radius, top, radius]),
        (44.99, [radius, top, radius]),
        (45.0, [-radius, top, radius]),
        (135.0, [-radius, top, -radius]),
        (225.0, [radius, top, -radius]),
        (315.0, [radius, top, radius]),
    ] {
        let scene = Scene::new(
            SceneMetadata {
                minecraft_data_version: VERSION,
                ..Default::default()
            },
            vec![Region {
                name: "cushion".into(),
                origin: [0; 3],
                size: [1; 3],
                data_version: VERSION,
                palette: vec![BlockStateKey::simple("minecraft:air")],
                states: PackedIndices::new(1, vec![0], 1).unwrap(),
                block_entities: vec![],
                entities: vec![cushion(None, [yaw, 30.0])],
                pending_block_tick_count: 0,
                pending_fluid_tick_count: 0,
            }],
            vec![],
        )
        .unwrap();
        let mesh = build_entity_mesh(
            &scene,
            &EntityMeshInputs {
                materials: None,
                entities: &materials.snapshot(&scene),
                items: None,
                text: None,
                specials: &SpecialEntityRegistry::default(),
                limits: Default::default(),
            },
        )
        .unwrap();
        assert!(mesh.diagnostics.is_empty(), "{:?}", mesh.diagnostics);
        assert_eq!(mesh.statistics.boxes, 1);
        assert_eq!(mesh.statistics.cutout_quads, 6);
        let page = &mesh.pages[0];
        let top_face = page
            .quads
            .iter()
            .find(|quad| quad.normal(page) == [0.0, 1.0, 0.0])
            .unwrap();
        let index = top_face
            .uvs
            .iter()
            .position(|&uv| decode_uv(uv) == [0.25, 0.0])
            .unwrap();
        for (actual, expected) in top_face.positions(page)[index].into_iter().zip(corner) {
            assert!(
                (actual - expected).abs() < 1e-6,
                "yaw {yaw}: {actual} versus {expected}"
            );
        }
        let bottom_face = page
            .quads
            .iter()
            .find(|quad| quad.normal(page) == [0.0, -1.0, 0.0])
            .unwrap();
        assert!(
            bottom_face
                .positions(page)
                .iter()
                .all(|vertex| (vertex[1] - 0.005 / 16.0).abs() < 1e-6)
        );
    }
}

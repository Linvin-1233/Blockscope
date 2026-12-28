use blockscope_material::{AssetSource, MaterialSet, MaterialSnapshot};
use blockscope_mesh::{
    BlockCatalog, MeshLimits, NO_TEXTURE, RenderLayer, SurfaceCatalog, build_mesh,
    region_palette_id,
};
use blockscope_scene::{BlockStateKey, PackedIndices, Region, Scene, SceneMetadata};
use std::fs::{self, File};
use std::io::BufWriter;
use std::path::Path;
use std::sync::Arc;

fn write_texture(path: &Path) {
    let mut rgba = Vec::with_capacity(16 * 16 * 4);
    for y in 0..16 {
        for x in 0..16 {
            let color = match (x < 8, y < 8) {
                (true, true) => [220, 40, 40, 255],
                (false, true) => [40, 200, 60, 255],
                (true, false) => [40, 80, 220, 255],
                (false, false) => [230, 200, 40, 255],
            };
            rgba.extend_from_slice(&color);
        }
    }

    let file = File::create(path).unwrap();
    let mut encoder = png::Encoder::new(BufWriter::new(file), 16, 16);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(&rgba).unwrap();
    writer.finish().unwrap();
}

fn write_pack(root: &Path) {
    let assets = root.join("assets/minecraft");
    fs::create_dir_all(assets.join("blockstates")).unwrap();
    fs::create_dir_all(assets.join("models/block")).unwrap();
    fs::create_dir_all(assets.join("textures/block")).unwrap();

    fs::write(
        assets.join("blockstates/test_cube.json"),
        r##"{ "variants": { "": { "model": "block/test_cube" } } }"##,
    )
    .unwrap();
    fs::write(
        assets.join("models/block/cube.json"),
        r##"{
            "elements": [
                {
                    "from": [0, 0, 0],
                    "to": [16, 16, 16],
                    "faces": {
                        "down":  { "texture": "#all", "cullface": "down" },
                        "up":    { "texture": "#all", "cullface": "up" },
                        "north": { "texture": "#all", "cullface": "north" },
                        "south": { "texture": "#all", "cullface": "south" },
                        "west":  { "texture": "#all", "cullface": "west" },
                        "east":  { "texture": "#all", "cullface": "east" }
                    }
                }
            ]
        }"##,
    )
    .unwrap();
    fs::write(
        assets.join("models/block/cube_all.json"),
        r##"{
            "parent": "block/cube",
            "textures": {
                "down": "#all", "up": "#all", "north": "#all",
                "south": "#all", "west": "#all", "east": "#all"
            }
        }"##,
    )
    .unwrap();
    fs::write(
        assets.join("models/block/test_cube.json"),
        r##"{
            "parent": "block/cube_all",
            "textures": { "all": "block/test_texture" }
        }"##,
    )
    .unwrap();
    write_texture(&assets.join("textures/block/test_texture.png"));
}

fn materials(root: &Path) -> MaterialSet {
    let mut source = AssetSource::new();
    source.add_dir(root).unwrap();
    MaterialSet::open(source).unwrap()
}

fn state(name: &str) -> BlockStateKey {
    BlockStateKey::simple(name)
}

fn fixture() -> (tempfile::TempDir, MaterialSet) {
    let pack = tempfile::tempdir().unwrap();
    write_pack(pack.path());
    let materials = materials(pack.path());
    (pack, materials)
}

#[test]
fn portal_snapshot_uses_projected_texture_ids_instead_of_particles() {
    let pack = tempfile::tempdir().unwrap();
    let assets = pack.path().join("assets/minecraft");
    for path in [
        "textures/environment",
        "textures/entity",
        "textures/block",
        "blockstates",
        "models/block",
    ] {
        fs::create_dir_all(assets.join(path)).unwrap();
    }
    for path in ["environment/end_sky", "entity/end_portal", "block/obsidian"] {
        write_texture(&assets.join(format!("textures/{path}.png")));
    }
    for block in ["end_portal", "end_gateway"] {
        fs::write(
            assets.join(format!("blockstates/{block}.json")),
            r#"{"variants":{"":{"model":"minecraft:block/end_portal"}}}"#,
        )
        .unwrap();
    }
    fs::write(
        assets.join("models/block/end_portal.json"),
        r#"{"textures":{"particle":"minecraft:block/obsidian"}}"#,
    )
    .unwrap();
    let materials = materials(pack.path());
    let states = [
        state("minecraft:end_portal"),
        state("minecraft:end_gateway"),
    ];
    let snapshot = materials.snapshot(states.iter().cloned());
    let mut merged = blockscope_material::TextureSet::new();
    merged.insert_rgba(1, 1, vec![255; 4]).unwrap();
    let offset = merged.append(snapshot.textures()).unwrap();
    for (state, layers) in states.iter().zip([15, 16]) {
        let block = snapshot.resolve(state);
        assert!(block.known);
        assert!(!block.occludes());
        assert_eq!(block.layer, RenderLayer::Opaque);
        let id = block.model.quads[0].texture;
        assert_eq!(merged.portal_effect(id + offset).unwrap().layers, layers);
        assert!(
            block
                .model
                .quads
                .iter()
                .all(|q| q.texture == id && !q.shade)
        );
        assert!(Arc::ptr_eq(&block.model, &materials.resolve(state).model));
    }
    assert_eq!(snapshot.textures().bytes(), 2 * 16 * 16 * 4);
    assert_eq!(snapshot.textures().len(), 4);
    assert!(snapshot.textures().missing_paths().is_empty());
}

#[test]
fn gateway_culls_the_combined_stair_back_but_keeps_partial_and_transparent_faces() {
    let (pack, materials) = fixture();
    let assets = pack.path().join("assets/minecraft");
    fs::write(
        assets.join("blockstates/oak_stairs.json"),
        r#"{"variants":{
            "facing=east,half=bottom,shape=straight":{"model":"block/oak_stairs"},
            "facing=south,half=bottom,shape=straight":{"model":"block/oak_stairs","y":90}
        }}"#,
    )
    .unwrap();
    fs::write(
        assets.join("models/block/oak_stairs.json"),
        r##"{"textures":{"all":"block/test_texture"},"elements":[
            {"from":[0,0,0],"to":[16,8,16],"faces":{
                "east":{"texture":"#all","cullface":"east"},
                "west":{"texture":"#all","cullface":"west"}
            }},
            {"from":[8,8,0],"to":[16,16,16],"faces":{
                "east":{"texture":"#all","cullface":"east"},
                "west":{"texture":"#all","cullface":"west"}
            }}
        ]}"##,
    )
    .unwrap();
    let stairs = |facing: &str| {
        BlockStateKey::new(
            "minecraft:oak_stairs",
            [
                ("facing".into(), facing.into()),
                ("half".into(), "bottom".into()),
                ("shape".into(), "straight".into()),
            ]
            .into(),
        )
    };
    let palette = vec![
        state("minecraft:end_gateway"),
        stairs("east"),
        state("minecraft:glass"),
        stairs("south"),
    ];
    let scene = Scene::new(
        SceneMetadata::default(),
        vec![Region {
            name: "gateway-stairs".into(),
            origin: [0; 3],
            size: [3, 1, 3],
            data_version: 0,
            palette: palette.clone(),
            states: PackedIndices::from_values(2, &[0, 1, 0, 2, 3, 2, 2, 0, 2]).unwrap(),
            block_entities: vec![],
            entities: vec![],
            pending_fluid_tick_count: 0,
            pending_block_tick_count: 0,
        }],
        vec![],
    )
    .unwrap();
    let snapshot = materials.snapshot(palette);
    let surfaces = SurfaceCatalog::new(&scene, &snapshot);
    let mut scratch = surfaces.scratch().unwrap();
    let mut face_visible = |position, normal| {
        scratch
            .faces(&surfaces, position, |p| {
                region_palette_id(&scene.regions[0], p.map(i64::from)).map(|id| [0, id])
            })
            .any(|(_, _, n)| n == normal)
    };
    assert!(
        !face_visible([2, 0, 0], [-1.0, 0.0, 0.0]),
        "both stair back quads together cover the west-facing gateway face"
    );
    assert!(
        !face_visible([1, 0, 2], [0.0, 0.0, -1.0]),
        "the rotated stair back still covers the north-facing gateway face"
    );
    assert!(
        face_visible([0, 0, 0], [1.0, 0.0, 0.0]),
        "recessed stair front"
    );
    assert!(
        face_visible([2, 0, 0], [0.0, 0.0, 1.0]),
        "transparent neighbor"
    );
}

#[test]
fn snapshot_matches_live_resolution() {
    let (_pack, materials) = fixture();
    let states = [
        state("minecraft:air"),
        state("minecraft:test_cube"),
        state("minecraft:stone"),
        state("minecraft:water"),
        state("minecraft:definitely_not_a_block"),
    ];

    let snapshot = materials.snapshot(states.iter().cloned());

    assert_eq!(snapshot.len(), 4, "air must not occupy a snapshot entry");
    for state in &states {
        let live = materials.resolve(state);
        let shared = snapshot.resolve(state);
        assert_eq!(live.known, shared.known, "known for {}", state.canonical());
        assert_eq!(live.layer, shared.layer, "layer for {}", state.canonical());
        assert_eq!(live.color, shared.color, "color for {}", state.canonical());
        assert_eq!(
            live.model.quads.len(),
            shared.model.quads.len(),
            "quads for {}",
            state.canonical()
        );
        if !state.is_air() {
            assert!(
                Arc::ptr_eq(&live.model, &shared.model),
                "snapshot must reuse the resolved model for {}",
                state.canonical()
            );
        }
        assert_eq!(
            snapshot.info_for(state),
            materials.info_for(state),
            "info for {}",
            state.canonical()
        );
    }

    assert_eq!(snapshot.textures().len(), materials.textures().len());
}

#[test]
fn snapshot_shares_texture_storage_with_the_live_set() {
    let (_pack, materials) = fixture();
    let snapshot = materials.snapshot([state("minecraft:test_cube")]);
    let live = materials.textures();

    assert!(!snapshot.textures().is_empty());
    for id in 0..snapshot.textures().len() as u16 {
        let snapshot_texture = snapshot.textures().get(id).unwrap() as *const _;
        let live_texture = live.get(id).unwrap() as *const _;
        assert_eq!(
            snapshot_texture, live_texture,
            "snapshot texture {id} must share storage with the live set"
        );
    }
}

#[test]
fn snapshot_adds_a_water_style_for_waterlogged_blocks() {
    let (_pack, materials) = fixture();
    let mut slab = state("minecraft:oak_slab");
    slab.properties
        .insert("type".to_string(), "bottom".to_string());
    slab.properties
        .insert("waterlogged".to_string(), "true".to_string());

    let snapshot = materials.snapshot([slab]);
    let water = snapshot.resolve(&state("minecraft:water"));

    assert_eq!(water.layer, RenderLayer::Translucent);
    assert!(
        !water.model.quads.is_empty(),
        "waterlogged blocks need a shaped water style"
    );
}

#[test]
fn snapshot_keeps_texture_ids_valid() {
    let (_pack, materials) = fixture();
    let cube = state("minecraft:test_cube");
    let snapshot = materials.snapshot([cube.clone()]);

    let resolved = snapshot.resolve(&cube);
    assert!(!resolved.model.quads.is_empty());
    assert!(
        resolved
            .model
            .quads
            .iter()
            .any(|quad| quad.texture != NO_TEXTURE),
        "pack cube should be textured"
    );
    for quad in &resolved.model.quads {
        if quad.texture != NO_TEXTURE {
            assert!(
                snapshot.textures().get(quad.texture).is_some(),
                "texture id {} must exist in the snapshot",
                quad.texture
            );
        }
    }
}

#[test]
fn snapshot_handles_states_outside_the_set() {
    let (_pack, materials) = fixture();
    let snapshot = materials.snapshot([state("minecraft:stone")]);

    let missing = snapshot.resolve(&state("minecraft:oak_stairs"));
    assert!(!missing.known, "unresolved states report unknown");
    assert!(
        !missing.model.quads.is_empty(),
        "unknown states stay visible"
    );

    let air = snapshot.resolve(&state("minecraft:cave_air"));
    assert!(air.model.quads.is_empty(), "air resolves to no geometry");
}

#[test]
fn snapshot_is_send_and_sync() {
    fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<MaterialSnapshot>();
}

fn scene(states: &[&str]) -> Scene {
    let mut palette = vec![BlockStateKey::simple("minecraft:air")];
    palette.extend(states.iter().map(|name| BlockStateKey::simple(*name)));

    let size = [palette.len() as u32 - 1, 1, 1];
    let values: Vec<u32> = (1..palette.len() as u32).collect();
    let bits = PackedIndices::bits_for_palette(palette.len());
    let states = PackedIndices::from_values(bits, &values).unwrap();
    let region = Region {
        name: "snapshot".to_string(),
        origin: [0, 0, 0],
        size,
        data_version: 3953,
        palette,
        states,
        block_entities: Vec::new(),
        entities: Vec::new(),
        pending_block_tick_count: 0,
        pending_fluid_tick_count: 0,
    };

    Scene::new(SceneMetadata::default(), vec![region], Vec::new()).unwrap()
}

#[test]
fn scene_snapshot_ignores_unused_high_palette_slots_and_keeps_entity_states() {
    let (pack, baseline_materials) = fixture();
    let original = scene(&["minecraft:test_cube", "minecraft:stone"]);
    let baseline = baseline_materials.snapshot_for_scene(&original, []);
    let mut padded = original.clone();
    padded.regions[0].palette = (0..4096)
        .map(|id| state(&format!("example:unused_{id}")))
        .collect();
    padded.regions[0].palette[2] = state("minecraft:test_cube");
    padded.regions[0].palette[3072] = state("minecraft:stone");
    padded.regions[0].palette[4095] = state("minecraft:end_gateway");
    padded.regions[0].states = PackedIndices::from_values(12, &[2, 3072]).unwrap();
    let padded = Scene::new(padded.metadata, padded.regions, Vec::new()).unwrap();
    let padded_materials = materials(pack.path());
    let snapshot = padded_materials.snapshot_for_scene(&padded, []);
    assert_eq!(snapshot.len(), baseline.len());
    assert_eq!(snapshot.diagnostics(), baseline.diagnostics());
    assert_eq!(
        snapshot.textures().missing_paths(),
        baseline.textures().missing_paths()
    );
    assert_eq!(snapshot.textures().bytes(), baseline.textures().bytes());
    assert!(!snapshot.contains(&state("example:unused_4000")));
    assert!(!snapshot.contains(&state("minecraft:end_gateway")));
    assert_eq!(
        build_mesh(&padded, &snapshot, &MeshLimits::default()).unwrap(),
        build_mesh(&original, &baseline, &MeshLimits::default()).unwrap()
    );

    let entity_state = state("example:unused_4000");
    let snapshot = padded_materials.snapshot_for_scene(&padded, [entity_state.clone()]);
    assert!(snapshot.contains(&entity_state));
    assert!(!snapshot.contains(&state("minecraft:end_gateway")));
}

#[test]
fn snapshot_builds_the_same_mesh_as_the_live_set() {
    let (_pack, materials) = fixture();
    let scene = scene(&["minecraft:test_cube", "minecraft:stone", "minecraft:water"]);
    let palette = scene
        .regions
        .iter()
        .flat_map(|region| region.palette.iter().cloned());
    let snapshot = materials.snapshot(palette);

    let live = build_mesh(&scene, &materials, &MeshLimits::default()).unwrap();
    let shared = build_mesh(&scene, &snapshot, &MeshLimits::default()).unwrap();

    assert_eq!(live, shared);
}

#[test]
fn snapshot_serves_concurrent_meshing() {
    let (_pack, materials) = fixture();
    let scene = scene(&["minecraft:test_cube", "minecraft:stone", "minecraft:water"]);
    let palette = scene
        .regions
        .iter()
        .flat_map(|region| region.palette.iter().cloned());
    let snapshot = Arc::new(materials.snapshot(palette));

    let expected = build_mesh(&scene, snapshot.as_ref(), &MeshLimits::default()).unwrap();
    let workers = std::thread::available_parallelism()
        .map(std::num::NonZeroUsize::get)
        .unwrap_or(4)
        .min(8);
    let results: Vec<_> = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..workers)
            .map(|_| {
                scope.spawn(|| {
                    build_mesh(&scene, snapshot.as_ref(), &MeshLimits::default()).unwrap()
                })
            })
            .collect();
        handles
            .into_iter()
            .map(|handle| handle.join().expect("mesh worker panicked"))
            .collect()
    });

    for mesh in results {
        assert_eq!(mesh, expected, "concurrent meshing must be deterministic");
    }
}

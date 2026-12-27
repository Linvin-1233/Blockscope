use blockscope_material::{AssetSource, MaterialSet};
use blockscope_mesh::{BlockCatalog, FaceDirection, NO_TEXTURE};
use blockscope_scene::BlockStateKey;
use std::fs::{self, File};
use std::io::BufWriter;
use std::path::Path;

fn state(name: &str, props: &[(&str, &str)]) -> BlockStateKey {
    let mut state = BlockStateKey::simple(format!("minecraft:{name}"));
    for (key, value) in props {
        state.properties.insert((*key).into(), (*value).into());
    }
    state
}

fn texture(root: &Path, name: &str, width: u32, height: u32) {
    let path = root.join(format!("assets/minecraft/textures/{name}.png"));
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let mut encoder = png::Encoder::new(BufWriter::new(File::create(path).unwrap()), width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().unwrap();
    writer
        .write_image_data(&[180, 130, 80, 255].repeat(width as usize * height as usize))
        .unwrap();
    writer.finish().unwrap();
}

fn materials(root: &Path) -> MaterialSet {
    let mut source = AssetSource::new();
    source.add_dir(root).unwrap();
    MaterialSet::open(source).unwrap()
}

#[test]
fn typed_models_use_entity_atlases_without_blockstate_files() {
    let dir = tempfile::tempdir().unwrap();
    for (name, w, h) in [
        ("entity/shulker/shulker_red", 64, 64),
        ("entity/skeleton/skeleton", 64, 32),
        ("entity/bed/blue", 64, 64),
        ("entity/conduit/base", 32, 16),
        ("entity/decorated_pot/decorated_pot_base", 32, 32),
        ("entity/decorated_pot/decorated_pot_side", 16, 16),
        ("entity/copper_golem/exposed_copper_golem", 64, 64),
    ] {
        texture(dir.path(), name, w, h);
    }
    let materials = materials(dir.path());
    for name in [
        "red_shulker_box",
        "skeleton_skull",
        "blue_bed",
        "conduit",
        "decorated_pot",
        "exposed_copper_golem_statue",
    ] {
        let block = materials.resolve(&state(name, &[]));
        assert!(!block.model.is_full_cube, "{name}");
        assert!(
            block.model.quads.iter().all(|q| q.texture != NO_TEXTURE),
            "{name}"
        );
        assert!(
            block
                .model
                .quads
                .iter()
                .all(|q| materials.textures().get(q.texture).is_some()),
            "{name}"
        );
        assert!(materials.info_for(&state(name, &[])).unwrap().textured);
    }
    let conduit = materials.resolve(&state("conduit", &[]));
    for p in conduit.model.quads.iter().flat_map(|q| q.vertices) {
        assert!(p.into_iter().all(|v| v == 5.0 || v == 11.0), "{p:?}");
    }
}

#[test]
fn missing_entity_atlas_retains_exact_geometry_and_reports_missing_texture() {
    let materials = MaterialSet::open(AssetSource::new()).unwrap();
    let model = materials
        .resolve(&state("red_shulker_box", &[("facing", "up")]))
        .model;
    assert!(model.quads.iter().all(|q| q.texture == NO_TEXTURE));
    assert!(
        model
            .quads
            .iter()
            .flat_map(|q| q.vertices)
            .any(|p| (p[1] - 15.996).abs() < 0.0001)
    );
    assert_eq!(materials.diagnostics().missing_textures, 1);
    assert_eq!(
        materials.textures().missing_paths(),
        &["entity/shulker/shulker_red"]
    );
}

#[test]
fn real_pack_geometry_wins_over_chest_and_sign_atlases_without_loading_them() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("assets/minecraft");
    fs::create_dir_all(root.join("blockstates")).unwrap();
    fs::create_dir_all(root.join("models/block")).unwrap();
    for name in ["chest", "oak_sign", "oak_hanging_sign"] {
        fs::write(
            root.join(format!("blockstates/{name}.json")),
            r#"{"variants":{"":{"model":"block/override"}}}"#,
        )
        .unwrap();
    }
    fs::write(
        root.join("models/block/override.json"),
        r##"{"textures":{"all":"block/override"},"elements":[{"from":[2,3,4],"to":[10,12,13],"faces":{"up":{"texture":"#all"}}}]}"##,
    ).unwrap();
    for (name, width, height) in [
        ("block/override", 16, 16),
        ("entity/chest/normal", 64, 64),
        ("entity/signs/oak", 64, 32),
        ("entity/signs/hanging/oak", 64, 32),
    ] {
        texture(dir.path(), name, width, height);
    }
    let materials = materials(dir.path());
    for name in ["chest", "oak_sign", "oak_hanging_sign"] {
        let block = materials.resolve(&state(name, &[]));
        assert_eq!(block.model.quads.len(), 1, "{name}");
        for point in block.model.quads[0].vertices {
            assert!(
                (point[0] == 2.0 || point[0] == 10.0)
                    && point[1] == 12.0
                    && (point[2] == 4.0 || point[2] == 13.0),
                "{name}: {point:?}"
            );
        }
        assert_ne!(block.model.quads[0].texture, NO_TEXTURE);
    }
    assert_eq!(
        materials.textures().len(),
        1,
        "unused legacy atlases must not consume the texture budget"
    );
    assert_eq!(materials.textures().missing(), 0);
}

#[test]
fn modern_pack_bed_is_not_duplicated_or_charged_for_missing_legacy_atlas() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("assets/minecraft");
    fs::create_dir_all(root.join("blockstates")).unwrap();
    fs::create_dir_all(root.join("models/block")).unwrap();
    fs::write(
        root.join("blockstates/red_bed.json"),
        r#"{"variants":{"":{"model":"block/bed"}}}"#,
    )
    .unwrap();
    fs::write(root.join("models/block/bed.json"),r##"{"textures":{"bed":"block/red_bed"},"elements":[{"from":[0,3,0],"to":[16,9,16],"faces":{"up":{"texture":"#bed"}}}]}"##).unwrap();
    texture(dir.path(), "block/red_bed", 16, 16);
    let materials = materials(dir.path());
    let block = materials.resolve(&state("red_bed", &[]));
    assert_eq!(block.model.quads.len(), 1);
    assert_eq!(
        block.model.quads[0]
            .vertices
            .iter()
            .map(|p| p[1])
            .collect::<Vec<_>>(),
        vec![9.0; 4]
    );
    assert_eq!(materials.diagnostics().missing_textures, 0);
}

#[test]
fn appended_book_preserves_base_texture_ids_and_does_not_duplicate_pedestal() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("assets/minecraft");
    fs::create_dir_all(root.join("blockstates")).unwrap();
    fs::create_dir_all(root.join("models/block")).unwrap();
    fs::write(
        root.join("blockstates/lectern.json"),
        r#"{"variants":{"":{"model":"block/lectern"}}}"#,
    )
    .unwrap();
    fs::write(root.join("models/block/lectern.json"),r##"{"textures":{"wood":"block/oak_planks"},"elements":[{"from":[0,0,0],"to":[16,2,16],"faces":{"up":{"texture":"#wood"}}}]}"##).unwrap();
    texture(dir.path(), "block/oak_planks", 16, 16);
    // Modern atlas rename must not produce a false missing-texture diagnostic.
    texture(
        dir.path(),
        "entity/enchantment/enchanting_table_book",
        64,
        32,
    );
    let materials = materials(dir.path());
    let empty = materials.resolve(&state("lectern", &[("has_book", "false")]));
    let full = materials.resolve(&state("lectern", &[("has_book", "true")]));
    assert_eq!(empty.model.quads.len(), 1);
    assert_eq!(full.model.quads[0], empty.model.quads[0]);
    let base_id = full.model.quads[0].texture;
    assert!(
        full.model.quads[1..]
            .iter()
            .all(|q| q.texture != base_id && q.texture != NO_TEXTURE)
    );
    assert_eq!(
        full.model
            .quads
            .iter()
            .filter(|q| q.vertices.iter().all(|p| p[1] == 2.0))
            .count(),
        1
    );
    assert_eq!(materials.diagnostics().missing_textures, 0);
}

#[test]
fn a_pack_shell_with_an_inner_renderer_layer_is_not_a_full_cube_fast_path() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("assets/minecraft");
    fs::create_dir_all(root.join("blockstates")).unwrap();
    fs::create_dir_all(root.join("models/block")).unwrap();
    fs::write(
        root.join("blockstates/beacon.json"),
        r#"{"variants":{"":{"model":"block/beacon"}}}"#,
    )
    .unwrap();
    fs::write(
        root.join("models/block/beacon.json"),
        r##"{
        "textures":{"glass":"block/glass","core":"block/beacon"},
        "elements":[
            {"from":[0,0,0],"to":[16,16,16],"faces":{
                "north":{"texture":"#glass"},"south":{"texture":"#glass"},
                "west":{"texture":"#glass"},"east":{"texture":"#glass"},
                "up":{"texture":"#glass"},"down":{"texture":"#glass"}}},
            {"from":[3,3,3],"to":[13,14,13],"faces":{"up":{"texture":"#core"}}}
        ]}"##,
    )
    .unwrap();
    texture(dir.path(), "block/glass", 16, 16);
    texture(dir.path(), "block/beacon", 16, 16);
    let materials = materials(dir.path());
    let block = materials.resolve(&state("beacon", &[]));
    assert!(!block.model.is_full_cube);
    let inner = block
        .model
        .quads
        .iter()
        .find(|q| q.vertices.iter().all(|p| p[1] == 14.0))
        .unwrap();
    assert!(
        inner
            .vertices
            .iter()
            .all(|p| (p[0] == 3.0 || p[0] == 13.0) && (p[2] == 3.0 || p[2] == 13.0))
    );
    assert_ne!(inner.texture, block.model.quads[0].texture);
}

#[test]
fn legacy_hanging_sign_has_exact_board_front_uv_and_attached_chain_plane() {
    let dir = tempfile::tempdir().unwrap();
    texture(dir.path(), "entity/signs/hanging/oak", 64, 32);
    let materials = materials(dir.path());
    let block = materials.resolve(&state(
        "oak_hanging_sign",
        &[("rotation", "0"), ("attached", "true")],
    ));
    let front = block
        .model
        .quads
        .iter()
        .find(|q| {
            q.normal == FaceDirection::South.normal() && q.vertices.iter().all(|p| p[2] == 9.0)
        })
        .unwrap();
    for (p, uv) in front.vertices.iter().zip(front.uv) {
        assert!(p[1] == 0.0 || p[1] == 10.0);
        assert!(
            (uv[1]
                - if p[1] == 10.0 {
                    14.0 / 32.0
                } else {
                    24.0 / 32.0
                })
            .abs()
                < 0.0001
        );
    }
    assert!(
        block
            .model
            .quads
            .iter()
            .any(|q| q.vertices.iter().all(|p| p[2] == 8.0)
                && q.vertices.iter().any(|p| p[1] == 16.0))
    );
}

#[test]
fn supplied_jar_static_layers_are_textured_and_missing_atlas_free() {
    let Some(jar) = std::env::var_os("MINECRAFT_CLIENT_JAR") else {
        return;
    };
    let mut source = AssetSource::new();
    source.add_jar(Path::new(&jar)).unwrap();
    let materials = MaterialSet::open(source).unwrap();
    for (name, props) in [
        (
            "red_bed",
            vec![("facing", "north"), ("part", "head"), ("occupied", "false")],
        ),
        ("shulker_box", vec![("facing", "north")]),
        ("skeleton_skull", vec![("rotation", "4")]),
        ("wither_skeleton_skull", vec![("rotation", "0")]),
        ("zombie_head", vec![("rotation", "0")]),
        ("creeper_head", vec![("rotation", "0")]),
        ("chest", vec![("facing", "east"), ("type", "single")]),
        ("trapped_chest", vec![("facing", "west"), ("type", "left")]),
        ("ender_chest", vec![("facing", "south"), ("type", "single")]),
        ("beacon", vec![]),
        ("player_head", vec![("rotation", "0")]),
        ("piglin_head", vec![("rotation", "2")]),
        ("dragon_head", vec![("rotation", "8")]),
        ("white_banner", vec![("rotation", "0")]),
        ("white_wall_banner", vec![("facing", "south")]),
        (
            "decorated_pot",
            vec![("facing", "north"), ("cracked", "false")],
        ),
        ("conduit", vec![]),
        (
            "bell",
            vec![
                ("attachment", "floor"),
                ("facing", "east"),
                ("powered", "false"),
            ],
        ),
        (
            "lectern",
            vec![
                ("facing", "west"),
                ("has_book", "true"),
                ("powered", "false"),
            ],
        ),
        ("enchanting_table", vec![]),
        (
            "oak_hanging_sign",
            vec![("rotation", "0"), ("attached", "true")],
        ),
    ] {
        let block = materials.resolve(&state(name, &props));
        assert!(!block.model.quads.is_empty(), "{name}");
        assert!(
            block.model.quads.iter().all(|q| q.texture != NO_TEXTURE),
            "{name}: {:?}",
            materials.textures().missing_paths()
        );
        assert!(!block.model.is_full_cube, "{name}");
    }
    if materials
        .source()
        .read("assets/minecraft/textures/entity/copper_golem/copper_golem.png")
        .unwrap()
        .is_some()
    {
        for oxidation in ["", "exposed_", "weathered_", "oxidized_"] {
            for wax in ["", "waxed_"] {
                for pose in ["standing", "running", "sitting", "star"] {
                    let name = format!("{wax}{oxidation}copper_golem_statue");
                    let block = materials.resolve(&state(
                        &name,
                        &[("facing", "east"), ("copper_golem_pose", pose)],
                    ));
                    assert!(!block.model.is_full_cube);
                    assert!(
                        block.model.quads.iter().all(|q| q.texture != NO_TEXTURE),
                        "{name}/{pose}"
                    );
                    assert!(
                        block
                            .model
                            .quads
                            .iter()
                            .any(|q| q.vertices.iter().any(|p| p[1] > 4.0))
                    );
                }
            }
        }
    }
    if materials
        .source()
        .read("assets/minecraft/textures/entity/chest/copper.png")
        .unwrap()
        .is_some()
    {
        for oxidation in ["", "exposed_", "weathered_", "oxidized_"] {
            for wax in ["", "waxed_"] {
                for half in ["single", "left", "right"] {
                    let name = format!("{wax}{oxidation}copper_chest");
                    let block =
                        materials.resolve(&state(&name, &[("facing", "north"), ("type", half)]));
                    assert!(!block.model.is_full_cube);
                    assert!(
                        block.model.quads.iter().all(|q| q.texture != NO_TEXTURE),
                        "{name}/{half}"
                    );
                }
            }
        }
    }
    assert_eq!(
        materials.diagnostics().missing_textures,
        0,
        "{:?}",
        materials.textures().missing_paths()
    );
}

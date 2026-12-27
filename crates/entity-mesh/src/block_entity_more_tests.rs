use super::tests::*;
use super::*;
use blockscope_nbt::NbtTagType;

#[test]
fn legal_empty_display_is_processed_but_not_reported_rendered() {
    let dir = tempfile::tempdir().unwrap();
    let scene = scene("minecraft:campfire", NbtCompound::default());
    let mut mesh = empty_mesh(&scene);
    append(&scene, &assets(dir.path()), &mut mesh, &Default::default()).unwrap();
    assert_eq!(mesh.statistics.block_entities, 1);
    assert_eq!(mesh.statistics.rendered_block_entities, 0);
    assert!(mesh.diagnostics.is_empty());
}

#[test]
fn saved_positive_beacon_levels_report_missing_beam_context_without_geometry() {
    for (level, expected) in [
        (Some(1), &[MISSING_CONTEXT][..]),
        (Some(0), &[][..]),
        (None, &[][..]),
    ] {
        let mut data = NbtCompound::default();
        if let Some(level) = level {
            data.insert("Levels".into(), NbtValue::Int(level));
        }
        let scene = scene("minecraft:beacon", data);
        let mut mesh = empty_mesh(&scene);
        let replacements =
            append(&scene, &AssetSource::new(), &mut mesh, &Default::default()).unwrap();
        assert_eq!(
            mesh.diagnostics.iter().map(|d| d.code).collect::<Vec<_>>(),
            expected,
            "saved Levels={level:?}"
        );
        assert!(mesh.pages.is_empty());
        assert!(replacements.is_empty());
    }
}

#[test]
fn static_skull_reports_failed_atlas_only_when_its_prepared_material_used_the_fallback() {
    let dir = tempfile::tempdir().unwrap();
    write_json(
        dir.path(),
        "assets/minecraft/blockstates/skeleton_wall_skull.json",
        r#"{"variants":{"":{"model":"minecraft:block/skull_override"}}}"#,
    );
    write_json(
        dir.path(),
        "assets/minecraft/models/block/skull_override.json",
        r#"{"elements":[{"from":[0,0,0],"to":[8,8,8],"faces":{"north":{"texture":"minecraft:block/override_missing"}}}]}"#,
    );
    let mut wall = scene("minecraft:skeleton_wall_skull", NbtCompound::default())
        .regions
        .remove(0);
    wall.name = "pack override".into();
    wall.origin = [3, 0, 0];
    let scene = Scene::new(
        Default::default(),
        vec![
            scene("minecraft:skeleton_skull", NbtCompound::default())
                .regions
                .remove(0),
            wall,
        ],
        vec![],
    )
    .unwrap();
    let prepare = |include_block_entity_details| {
        let materials = blockscope_material::MaterialSet::open(assets(dir.path())).unwrap();
        let snapshot = materials.snapshot(scene.regions.iter().flat_map(|r| r.palette.clone()));
        crate::prepare_entity_mesh(
            &scene,
            Some(&materials),
            Some(&snapshot),
            &Default::default(),
            crate::EntityContentOptions {
                include_entities: false,
                include_block_entity_details,
            },
            crate::ScenePreparationOptions::default().max_texture_bytes,
        )
        .unwrap()
    };
    let prepared = prepare(true);
    let diagnostics = &prepared.mesh.diagnostics;
    assert_eq!(
        diagnostics.iter().map(|d| d.code).collect::<Vec<_>>(),
        [MISSING_TEXTURE]
    );
    assert_eq!(diagnostics[0].region, "details");
    assert!(diagnostics[0].message.contains("texture:"));
    assert!(diagnostics[0].message.contains("entity/skeleton/skeleton"));
    assert!(prepared.suppressed_blocks.is_empty());
    assert!(prepare(false).mesh.diagnostics.is_empty());

    write_png(dir.path(), "entity/skeleton/skeleton", 1, 1, &[255; 4]);
    assert!(prepare(true).mesh.diagnostics.is_empty());
}

#[test]
fn missing_visible_slot_uses_vanilla_container_slot_zero_default() {
    let mut value = stack("minecraft:apple", 1, 0);
    if let NbtValue::Compound(data) = &mut value {
        data.entries.remove("Slot");
    }
    let mut data = NbtCompound::default();
    data.insert("Items".into(), list(vec![value], NbtTagType::Compound));
    let stacks = collect_block_entity_item_stacks(&scene("minecraft:campfire", data));
    assert_eq!(stacks[0].0.id, "minecraft:apple");
}

#[test]
fn all_sixteen_banner_dyes_survive_saved_layer_order() {
    let dir = tempfile::tempdir().unwrap();
    write_png(dir.path(), "entity/banner/border", 1, 1, &[255; 4]);
    let names = [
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
    let expected = [
        0xF9FFFEu32,
        0xF9801D,
        0xC74EBD,
        0x3AB3DA,
        0xFED83D,
        0x80C71F,
        0xF38BAA,
        0x474F52,
        0x9D9D97,
        0x169C9C,
        0x8932B8,
        0x3C44AA,
        0x835432,
        0x5E7C16,
        0xB02E26,
        0x1D1D21,
    ];
    let mut data = NbtCompound::default();
    data.insert(
        "patterns".into(),
        list(
            names
                .into_iter()
                .map(|name| pattern("minecraft:border", name))
                .collect(),
            NbtTagType::Compound,
        ),
    );
    let scene = scene("minecraft:red_wall_banner", data);
    let mut mesh = empty_mesh(&scene);
    append(&scene, &assets(dir.path()), &mut mesh, &Default::default()).unwrap();
    let quads: Vec<_> = mesh.pages.iter().flat_map(|p| &p.quads).collect();
    let per_layer = quads.len() / 16;
    assert!(per_layer > 0);
    for (index, color) in expected.into_iter().enumerate() {
        let rgba = [(color >> 16) as u8, (color >> 8) as u8, color as u8, 255];
        assert!(
            quads[index * per_layer..(index + 1) * per_layer]
                .iter()
                .all(|q| q.color == rgba)
        );
    }
    assert_eq!(mesh.textures.len(), 1);
}
#[test]
fn modern_registry_asset_id_and_resource_overlay_are_authoritative() {
    let base = tempfile::tempdir().unwrap();
    let overlay = tempfile::tempdir().unwrap();
    write_json(
        base.path(),
        "data/witness/banner_pattern/marker.json",
        r#"{"asset_id":"minecraft:border"}"#,
    );
    write_png(base.path(), "entity/banner/border", 1, 1, &[1, 2, 3, 255]);
    write_png(
        overlay.path(),
        "entity/banner/border",
        1,
        1,
        &[4, 5, 6, 255],
    );
    let mut source = assets(base.path());
    source.add_overlay_dir(overlay.path()).unwrap();
    let mut data = NbtCompound::default();
    data.insert(
        "patterns".into(),
        list(
            vec![pattern("witness:marker", "white")],
            NbtTagType::Compound,
        ),
    );
    let scene = scene("minecraft:white_banner", data);
    let mut mesh = empty_mesh(&scene);
    append(&scene, &source, &mut mesh, &Default::default()).unwrap();
    assert!(mesh.diagnostics.is_empty());
    for q in mesh.pages.iter().flat_map(|p| &p.quads) {
        assert_eq!(mesh.textures.get(q.texture).unwrap().rgba, [4, 5, 6, 255]);
    }
}
#[test]
fn old_banner_hash_fields_and_new_registry_fields_produce_identical_uv_color() {
    let dir = tempfile::tempdir().unwrap();
    write_png(
        dir.path(),
        "entity/banner/diagonal_up_right",
        1,
        1,
        &[255; 4],
    );
    let mut old_layer = NbtCompound::default();
    old_layer.insert("Pattern".into(), NbtValue::String("rd".into()));
    old_layer.insert("Color".into(), NbtValue::Int(14));
    let mut old = NbtCompound::default();
    old.insert(
        "Patterns".into(),
        list(vec![NbtValue::Compound(old_layer)], NbtTagType::Compound),
    );
    let mut modern = NbtCompound::default();
    modern.insert(
        "patterns".into(),
        list(
            vec![pattern("minecraft:diagonal_up_right", "red")],
            NbtTagType::Compound,
        ),
    );
    let mut old_scene = scene("minecraft:white_banner", old);
    old_scene.regions[0].data_version = 3465;
    let modern_scene = scene("minecraft:white_banner", modern);
    let mut a = empty_mesh(&old_scene);
    let mut b = empty_mesh(&modern_scene);
    let source = assets(dir.path());
    append(&old_scene, &source, &mut a, &Default::default()).unwrap();
    append(&modern_scene, &source, &mut b, &Default::default()).unwrap();
    assert_eq!(a.pages, b.pages);
}
#[test]
fn shelf_uses_on_shelf_context_and_saved_bottom_alignment() {
    let dir = tempfile::tempdir().unwrap();
    item_pack(dir.path());
    write_json(
        dir.path(),
        "assets/minecraft/models/item/witness.json",
        r##"{
        "textures":{"all":"minecraft:item/witness"},
        "display":{"fixed":{"scale":[2,2,2]},"on_shelf":{"scale":[0.5,0.5,0.5]}},
        "elements":[{"from":[0,0,0],"to":[16,16,16],"faces":{"north":{"texture":"#all"},"south":{"texture":"#all"}}}]
    }"##,
    );
    let mut data = NbtCompound::default();
    data.insert(
        "Items".into(),
        list(vec![stack("minecraft:witness", 1, 0)], NbtTagType::Compound),
    );
    data.insert("align_items_to_bottom".into(), NbtValue::Byte(1));
    let mut scene = scene("minecraft:oak_shelf", data);
    scene.regions[0].data_version = 4903;
    let mut mesh = empty_mesh(&scene);
    append(&scene, &assets(dir.path()), &mut mesh, &Default::default()).unwrap();
    assert!(mesh.diagnostics.is_empty(), "{:?}", mesh.diagnostics);
    let points: Vec<_> = mesh
        .pages
        .iter()
        .flat_map(|p| p.quads.iter().flat_map(|q| q.positions(p)))
        .collect();
    let min_y = points.iter().map(|p| p[1]).fold(f32::INFINITY, f32::min);
    let max_y = points
        .iter()
        .map(|p| p[1])
        .fold(f32::NEG_INFINITY, f32::max);
    assert!((min_y - 0.25).abs() < 1e-6);
    assert!((max_y - 0.375).abs() < 1e-6);
}
#[test]
fn brushable_requires_real_dusted_state_and_understands_legacy_direction_codec() {
    let dir = tempfile::tempdir().unwrap();
    item_pack(dir.path());
    let mut data = NbtCompound::default();
    data.insert("item".into(), stack("minecraft:witness", 1, 0));
    data.insert("hit_direction".into(), NbtValue::Int(5));
    let mut scene = scene("minecraft:suspicious_gravel", data);
    scene.regions[0].palette[0]
        .properties
        .insert("dusted".into(), "3".into());
    let mut mesh = empty_mesh(&scene);
    append(&scene, &assets(dir.path()), &mut mesh, &Default::default()).unwrap();
    assert!(mesh.diagnostics.is_empty());
    let points: Vec<_> = mesh
        .pages
        .iter()
        .flat_map(|p| p.quads.iter().flat_map(|q| q.positions(p)))
        .collect();
    let center: [f32; 3] = std::array::from_fn(|axis| {
        points.iter().map(|p| p[axis]).sum::<f32>() / points.len() as f32
    });
    for (actual, expected) in center.into_iter().zip([0.955, 0.5, 0.5]) {
        assert!((actual - expected).abs() < 1e-5);
    }
    scene.regions[0].palette[0]
        .properties
        .insert("dusted".into(), "0".into());
    assert!(collect_block_entity_item_stacks(&scene).is_empty());
}
#[test]
fn vault_reads_only_shared_visible_display_not_server_reward_inventory() {
    let mut shared = NbtCompound::default();
    shared.insert("display_item".into(), stack("minecraft:apple", 1, 0));
    let mut server = NbtCompound::default();
    server.insert("display_item".into(), stack("minecraft:diamond", 64, 0));
    let mut data = NbtCompound::default();
    data.insert("shared_data".into(), NbtValue::Compound(shared));
    data.insert("server_data".into(), NbtValue::Compound(server));
    let mut scene = scene("minecraft:vault", data);
    scene.regions[0].data_version = 3700;
    assert!(collect_block_entity_item_stacks(&scene).is_empty());
    scene.regions[0].data_version = 3837;
    let stacks = collect_block_entity_item_stacks(&scene);
    assert_eq!(
        stacks
            .iter()
            .map(|(s, _)| s.id.as_str())
            .collect::<Vec<_>>(),
        ["minecraft:apple"]
    );
}

#[test]
fn vault_renders_vanilla_flat_cluster_when_the_registry_matches() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    item_pack(root);
    write_json(
        root,
        "assets/minecraft/items/apple.json",
        r#"{"model":{"type":"minecraft:model","model":"minecraft:item/apple"}}"#,
    );
    write_json(
        root,
        "assets/minecraft/models/item/apple.json",
        r##"{"textures":{"all":"minecraft:item/witness"},"elements":[
        {"from":[0,0,7.75],"to":[16,16,8.25],"faces":{
            "north":{"texture":"#all"},"south":{"texture":"#all"}}}]}"##,
    );
    let mut shared = NbtCompound::default();
    shared.insert("display_item".into(), stack("minecraft:apple", 33, 0));
    let mut data = NbtCompound::default();
    data.insert("shared_data".into(), NbtValue::Compound(shared));
    let mut scene = scene("minecraft:vault", data);
    scene.regions[0].data_version = 4903;
    let mesh_positions = |mesh: &EntityMesh| {
        mesh.pages
            .iter()
            .flat_map(|page| page.quads.iter().map(|quad| quad.positions(page)))
            .collect::<Vec<_>>()
    };
    let mut fallback = empty_mesh(&scene);
    append(&scene, &assets(root), &mut fallback, &Default::default()).unwrap();
    assert_eq!(fallback.diagnostics.len(), 1);
    assert_eq!(fallback.diagnostics[0].code, MISSING_CONTEXT);
    let fallback_positions = mesh_positions(&fallback);
    assert_eq!(fallback_positions.len(), 2);

    // Apple offsets captured from the official renderMultipleFromCount in each release.
    for (versions, id, offsets) in [
        (
            &[4554, 4556, 4671][..],
            893,
            [
                [0.029955583, 0.033552736],
                [-0.013_270_4, -0.046_746_89],
                [0.025682626, -0.060_517_36],
            ],
        ),
        (
            &[4786, 4788, 4790][..],
            894,
            [
                [0.029995896, 0.062_488_24],
                [0.060434625, 0.042760547],
                [0.069_048_79, 0.062249478],
            ],
        ),
        (
            &[4903][..],
            921,
            [
                [0.033019263, -0.017349109],
                [0.038311254, 0.005818427],
                [0.021510808, -0.030238027],
            ],
        ),
        (
            &[5023][..],
            1007,
            [
                [0.031_487_42, -0.066_898_18],
                [-0.062479574, 0.054535776],
                [0.023596717, -0.045377694],
            ],
        ),
    ] {
        write_json(
            root,
            "reports/registries.json",
            &format!(
                r#"{{"minecraft:item":{{"entries":{{"minecraft:apple":{{"protocol_id":{id}}}}}}}}}"#
            ),
        );
        for &version in versions {
            scene.regions[0].data_version = version;
            write_json(
                root,
                "version.json",
                &format!(r#"{{"world_version":{version}}}"#),
            );
            let mut mesh = empty_mesh(&scene);
            append(&scene, &assets(root), &mut mesh, &Default::default()).unwrap();
            assert!(
                mesh.diagnostics.is_empty(),
                "{version}: {:?}",
                mesh.diagnostics
            );
            let positions = mesh_positions(&mesh);
            assert_eq!(positions.len(), 8);
            assert_eq!(positions[..2], fallback_positions);
            for ((copy, [x, y]), z) in positions
                .as_chunks::<2>()
                .0
                .iter()
                .skip(1)
                .zip(offsets)
                .zip([0.046875, 0.09375, 0.140625])
            {
                for (axis, expected) in [x, y, z].into_iter().enumerate() {
                    let actual = copy[0][0][axis] - positions[0][0][axis];
                    assert!(
                        (actual - expected).abs() < 1e-7,
                        "{version} axis {axis}: {actual} != {expected}"
                    );
                }
            }
        }
    }
}

#[test]
fn existing_texture_ids_survive_new_detail_resources_and_corrupt_assets_are_diagnostic() {
    let dir = tempfile::tempdir().unwrap();
    write_png(dir.path(), "entity/banner/border", 1, 1, &[255; 4]);
    write_json(
        dir.path(),
        "assets/minecraft/textures/entity/banner/cross.png",
        "not a png",
    );
    let mut data = NbtCompound::default();
    data.insert(
        "patterns".into(),
        list(
            vec![
                pattern("minecraft:border", "white"),
                pattern("minecraft:cross", "red"),
            ],
            NbtTagType::Compound,
        ),
    );
    let scene = scene("minecraft:white_banner", data);
    let mut mesh = empty_mesh(&scene);
    mesh.textures
        .insert_rgba(1, 1, vec![77, 88, 99, 255])
        .unwrap();
    append(&scene, &assets(dir.path()), &mut mesh, &Default::default()).unwrap();
    assert_eq!(mesh.textures.get(0).unwrap().rgba, [77, 88, 99, 255]);
    assert!(
        mesh.pages
            .iter()
            .flat_map(|p| &p.quads)
            .all(|q| q.texture == 1)
    );
    assert_eq!(mesh.diagnostics[0].code, MISSING_TEXTURE);
}
#[test]
fn saved_spawner_model_reuses_entity_materials_without_adding_scene_entities() {
    let dir = tempfile::tempdir().unwrap();
    write_png(
        dir.path(),
        "entity/creeper/creeper",
        1,
        1,
        &[31, 41, 59, 255],
    );
    let mut entity = NbtCompound::default();
    entity.insert("id".into(), NbtValue::String("minecraft:creeper".into()));
    let mut spawn = NbtCompound::default();
    spawn.insert("entity".into(), NbtValue::Compound(entity));
    let mut data = NbtCompound::default();
    data.insert("SpawnData".into(), NbtValue::Compound(spawn));
    let mut scene = scene("minecraft:spawner", data);
    scene.regions[0].data_version = 4903;
    let mut mesh = empty_mesh(&scene);
    append(&scene, &assets(dir.path()), &mut mesh, &Default::default()).unwrap();
    assert!(scene.regions[0].entities.is_empty());
    assert_eq!(scene.regions[0].block_entities.len(), 1);
    assert!(mesh.diagnostics.is_empty(), "{:?}", mesh.diagnostics);
    assert_eq!(mesh.statistics.entities, 0);
    assert_eq!(mesh.statistics.quads, 36);
    for q in mesh.pages.iter().flat_map(|p| &p.quads) {
        assert_eq!(
            mesh.textures.get(q.texture).unwrap().rgba,
            [31, 41, 59, 255]
        );
    }
    assert_eq!(mesh.textures.len(), 1);
}

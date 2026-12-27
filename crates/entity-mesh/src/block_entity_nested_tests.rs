use super::tests::*;
use super::*;
use blockscope_item::ItemRenderer;
use blockscope_nbt::{NbtList, NbtTagType};
use blockscope_scene::{BlockEntity, PackedIndices};
use blockscope_text::TextRenderer;

fn nested(id: &str, mut data: NbtCompound) -> Scene {
    data.insert("id".into(), NbtValue::String(id.into()));
    let mut spawn = NbtCompound::default();
    spawn.insert("entity".into(), NbtValue::Compound(data));
    let mut root = NbtCompound::default();
    root.insert("SpawnData".into(), NbtValue::Compound(spawn));
    let mut scene = scene("minecraft:spawner", root);
    scene.regions[0].data_version = 4903;
    scene
}

fn trial(state: Option<&str>, saved: Option<(&str, NbtCompound)>, version: i32) -> Scene {
    let mut root = NbtCompound::default();
    if let Some((id, mut entity)) = saved {
        entity.insert("id".into(), NbtValue::String(id.into()));
        let mut spawn = NbtCompound::default();
        spawn.insert("entity".into(), NbtValue::Compound(entity));
        root.insert("spawn_data".into(), NbtValue::Compound(spawn));
    }
    let mut scene = scene("minecraft:trial_spawner", root);
    let region = &mut scene.regions[0];
    region.data_version = version;
    if let Some(state) = state {
        region.palette[0]
            .properties
            .insert("trial_spawner_state".into(), state.into());
    }
    scene
}

#[test]
fn saved_trial_preview_only_draws_in_spinning_states() {
    let dir = tempfile::tempdir().unwrap();
    let source = assets(dir.path());
    for version in [3698, 5023] {
        for (state, expected_quads) in [
            (Some("waiting_for_players"), 42),
            (Some("active"), 42),
            (Some("inactive"), 0),
            (Some("waiting_for_reward_ejection"), 0),
            (Some("ejecting_reward"), 0),
            (Some("cooldown"), 0),
            (None, 0),
        ] {
            // No zombie texture is supplied: only a visible preview may report its absence.
            let scene = trial(
                state,
                Some(("minecraft:zombie", NbtCompound::default())),
                version,
            );
            let mut mesh = empty_mesh(&scene);
            append(&scene, &source, &mut mesh, &Default::default()).unwrap();
            assert_eq!(mesh.statistics.quads, expected_quads, "{version} {state:?}");
            let expected_codes = if expected_quads == 0 {
                &[][..]
            } else {
                &[MISSING_TEXTURE][..]
            };
            assert_eq!(
                mesh.diagnostics.iter().map(|d| d.code).collect::<Vec<_>>(),
                expected_codes,
                "{version} {state:?}"
            );
        }
    }
}

#[test]
fn empty_trial_preview_only_reports_missing_context_in_spinning_states() {
    let source = AssetSource::new();
    for (state, expected_codes) in [
        ("inactive", &[][..]),
        ("waiting_for_players", &[MISSING_CONTEXT][..]),
    ] {
        let scene = trial(Some(state), None, 5023);
        let mut mesh = empty_mesh(&scene);
        append(&scene, &source, &mut mesh, &Default::default()).unwrap();
        assert!(mesh.pages.is_empty(), "{state}");
        assert_eq!(
            mesh.diagnostics.iter().map(|d| d.code).collect::<Vec<_>>(),
            expected_codes,
            "{state}"
        );
    }
}

#[test]
fn hidden_trial_preview_does_not_collect_or_prepare_resources() {
    let mut item = NbtCompound::default();
    item.insert("item".into(), stack("minecraft:witness", 1, 0));
    let mut text = NbtCompound::default();
    text.insert(
        "text".into(),
        NbtValue::String(r#"{"text":"witness"}"#.into()),
    );
    for (state, visible) in [("inactive", false), ("active", true)] {
        let item_scene = trial(
            Some(state),
            Some(("minecraft:item_display", item.clone())),
            5023,
        );
        let text_scene = trial(
            Some(state),
            Some(("minecraft:text_display", text.clone())),
            5023,
        );
        let items = collect_block_entity_item_stacks(&item_scene).len();
        let texts = collect_block_entity_text_components(&text_scene).len();
        let prepared = displays::prepare(&item_scene, &AssetSource::new(), &Default::default())
            .unwrap()
            .is_some();
        let count = usize::from(visible);
        assert_eq!((items, texts, prepared), (count, count, visible), "{state}");
    }
}

#[test]
fn trial_text_font_preparation_uses_only_visible_saved_previews() {
    let dir = tempfile::tempdir().unwrap();
    write_json(
        dir.path(),
        "assets/minecraft/font/default.json",
        r#"{"providers":[{"type":"space","advances":{" ":4}}]}"#,
    );
    write_json(
        dir.path(),
        "assets/minecraft/font/alt.json",
        r#"{"providers":[{"type":"bitmap","file":"minecraft:font/alt.png","ascent":1,"height":1,"chars":["A"]}]}"#,
    );
    write_png(dir.path(), "font/alt", 1, 1, &[255; 4]);
    let materials = blockscope_material::MaterialSet::open(assets(dir.path())).unwrap();
    let mut text = NbtCompound::default();
    text.insert(
        "text".into(),
        NbtValue::String(r#"{"text":"A","font":"minecraft:alt"}"#.into()),
    );
    let hidden = trial(
        Some("inactive"),
        Some(("minecraft:text_display", text.clone())),
        5023,
    );
    let visible = trial(
        Some("waiting_for_players"),
        Some(("text_display", text)),
        5023,
    );
    let empty = trial(
        Some("active"),
        Some(("minecraft:text_display", NbtCompound::default())),
        5023,
    );
    let prepare = |scene, max_texture_bytes| {
        crate::prepare_entity_mesh(
            scene,
            Some(&materials),
            None,
            &Default::default(),
            crate::EntityContentOptions {
                include_entities: false,
                include_block_entity_details: true,
            },
            max_texture_bytes,
        )
    };
    let prepared = prepare(&hidden, 4096).unwrap();
    assert_eq!(prepared.resources.text.fonts_loaded, 0);
    assert!(prepared.mesh.diagnostics.is_empty());
    let budgeted = prepare(&hidden, 0).unwrap();
    assert_eq!(budgeted.mesh.textures.bytes(), 0);
    let prepared = prepare(&visible, 4096).unwrap();
    assert_eq!(prepared.resources.text.fonts_loaded, 2);
    assert_eq!(prepared.mesh.statistics.quads, 1);
    assert!(prepared.mesh.diagnostics.is_empty());
    assert_eq!(prepare(&visible, 0).err().unwrap().code, "ASSET_LIMIT");
    let prepared = prepare(&empty, 4096).unwrap();
    assert_eq!(prepared.resources.text.fonts_loaded, 1);
    assert_eq!(prepared.mesh.statistics.quads, 0);
    assert!(prepared.mesh.diagnostics.is_empty());
}

fn block_pack(root: &std::path::Path) {
    write_png(root, "block/witness", 1, 1, &[13, 23, 37, 255]);
    write_json(
        root,
        "assets/minecraft/blockstates/witness.json",
        r#"{"variants":{"":{"model":"minecraft:block/witness"}}}"#,
    );
    write_json(
        root,
        "assets/minecraft/models/block/witness.json",
        r##"{
        "textures":{"all":"minecraft:block/witness"},
        "elements":[{"from":[0,0,0],"to":[16,16,16],"faces":{
            "north":{"texture":"#all"},"south":{"texture":"#all"},"east":{"texture":"#all"},
            "west":{"texture":"#all"},"up":{"texture":"#all"},"down":{"texture":"#all"}}}]
    }"##,
    );
}
fn centroid(mesh: &EntityMesh) -> [f32; 3] {
    let positions: Vec<_> = mesh
        .pages
        .iter()
        .flat_map(|p| p.quads.iter().flat_map(|q| q.positions(p)))
        .collect();
    std::array::from_fn(|axis| {
        positions.iter().map(|p| p[axis]).sum::<f32>() / positions.len() as f32
    })
}
#[test]
fn falling_block_display_prepares_saved_block_and_embeds_ordinary_geometry() {
    let dir = tempfile::tempdir().unwrap();
    block_pack(dir.path());
    let mut block = NbtCompound::default();
    block.insert("Name".into(), NbtValue::String("minecraft:witness".into()));
    let mut data = NbtCompound::default();
    data.insert("BlockState".into(), NbtValue::Compound(block));
    let scene = nested("minecraft:falling_block", data);
    let mut mesh = empty_mesh(&scene);
    append(&scene, &assets(dir.path()), &mut mesh, &Default::default()).unwrap();
    assert!(mesh.diagnostics.is_empty(), "{:?}", mesh.diagnostics);
    assert_eq!(mesh.statistics.quads, 6);
    for q in mesh.pages.iter().flat_map(|p| &p.quads) {
        assert_eq!(
            mesh.textures.get(q.texture).unwrap().rgba,
            [13, 23, 37, 255]
        );
    }
    let center = centroid(&mesh);
    let expected = [
        0.5,
        0.2 + 0.265625 * 30.0f32.to_radians().cos(),
        0.5 - 0.265625 * 0.5,
    ];
    for (a, b) in center.into_iter().zip(expected) {
        assert!((a - b).abs() < 1e-5, "{center:?}");
    }
}
#[test]
fn block_display_prepares_its_own_saved_block_request() {
    let dir = tempfile::tempdir().unwrap();
    block_pack(dir.path());
    let mut block = NbtCompound::default();
    block.insert("Name".into(), NbtValue::String("minecraft:witness".into()));
    let mut data = NbtCompound::default();
    data.insert("block_state".into(), NbtValue::Compound(block));
    let scene = nested("minecraft:block_display", data);
    let mut mesh = empty_mesh(&scene);
    append(&scene, &assets(dir.path()), &mut mesh, &Default::default()).unwrap();
    assert!(mesh.diagnostics.is_empty(), "{:?}", mesh.diagnostics);
    assert_eq!(mesh.statistics.quads, 6);
    assert!(
        mesh.pages.iter().flat_map(|p| &p.quads).all(|q| mesh
            .textures
            .get(q.texture)
            .unwrap()
            .rgba
            == [13, 23, 37, 255])
    );
    let center = centroid(&mesh);
    let y = 0.265625 * (30.0f32.to_radians().cos() + 0.5) + 0.2;
    let z = 0.265625 * (30.0f32.to_radians().cos() - 0.5) + 0.5;
    for (actual, expected) in center.into_iter().zip([0.765625, y, z]) {
        assert!((actual - expected).abs() < 1e-5, "{center:?}");
    }
}
#[test]
fn item_display_collects_real_stack_and_preserves_existing_texture_ids() {
    let dir = tempfile::tempdir().unwrap();
    item_pack(dir.path());
    let mut data = NbtCompound::default();
    data.insert("item".into(), stack("minecraft:witness", 1, 0));
    let scene = nested("minecraft:item_display", data);
    assert_eq!(
        collect_block_entity_item_stacks(&scene)[0].0.id,
        "minecraft:witness"
    );
    let mut mesh = empty_mesh(&scene);
    mesh.textures.insert_rgba(1, 1, vec![1, 2, 3, 255]).unwrap();
    append(&scene, &assets(dir.path()), &mut mesh, &Default::default()).unwrap();
    assert!(mesh.diagnostics.is_empty(), "{:?}", mesh.diagnostics);
    assert_eq!(mesh.statistics.quads, 6);
    assert_eq!(mesh.textures.get(0).unwrap().rgba, [1, 2, 3, 255]);
    for q in mesh.pages.iter().flat_map(|p| &p.quads) {
        assert_eq!(q.texture, 1);
        assert_eq!(
            mesh.textures.get(q.texture).unwrap().rgba,
            [11, 22, 33, 255]
        );
    }
    for (actual, expected) in centroid(&mesh).into_iter().zip([0.5, 0.2, 0.5]) {
        assert!((actual - expected).abs() < 1e-5);
    }
}
#[test]
fn nested_item_display_empty_air_and_zero_stacks_do_not_create_geometry_or_errors() {
    let dir = tempfile::tempdir().unwrap();
    for value in [
        None,
        Some(NbtValue::Compound(NbtCompound::default())),
        Some(stack("minecraft:air", 1, 0)),
        Some(stack("minecraft:witness", 0, 0)),
    ] {
        let mut data = NbtCompound::default();
        if let Some(value) = value {
            data.insert("item".into(), value);
        }
        let scene = nested("minecraft:item_display", data);
        assert!(collect_block_entity_item_stacks(&scene).is_empty());
        let mut mesh = empty_mesh(&scene);
        append(&scene, &assets(dir.path()), &mut mesh, &Default::default()).unwrap();
        assert!(mesh.pages.is_empty());
        assert!(mesh.diagnostics.is_empty(), "{:?}", mesh.diagnostics);
    }
}

#[test]
fn dropped_item_and_projectile_defaults_share_existing_item_collection() {
    let dir = tempfile::tempdir().unwrap();
    item_pack(dir.path());
    let mut data = NbtCompound::default();
    data.insert("Item".into(), stack("minecraft:witness", 1, 0));
    let scene = nested("minecraft:item", data);
    let mut mesh = empty_mesh(&scene);
    append(&scene, &assets(dir.path()), &mut mesh, &Default::default()).unwrap();
    assert!(mesh.diagnostics.is_empty(), "{:?}", mesh.diagnostics);
    assert!(
        mesh.pages.iter().flat_map(|p| &p.quads).all(|q| mesh
            .textures
            .get(q.texture)
            .unwrap()
            .rgba
            == [11, 22, 33, 255])
    );
    let projectile = nested("minecraft:snowball", NbtCompound::default());
    assert_eq!(
        collect_block_entity_item_stacks(&projectile)[0].0.id,
        "minecraft:snowball"
    );
}
#[test]
fn missing_projectile_default_item_remains_a_resource_diagnostic() {
    let dir = tempfile::tempdir().unwrap();
    let scene = nested("minecraft:snowball", NbtCompound::default());
    let mut mesh = empty_mesh(&scene);
    append(&scene, &assets(dir.path()), &mut mesh, &Default::default()).unwrap();
    assert!(mesh.pages.is_empty());
    assert_eq!(mesh.diagnostics[0].code, MISSING_ITEM);
}

#[test]
fn billboard_display_keeps_sprite_uvs_texture_and_spawner_placement() {
    let dir = tempfile::tempdir().unwrap();
    write_png(
        dir.path(),
        "entity/experience/experience_orb",
        1,
        1,
        &[19, 29, 39, 255],
    );
    let scene = nested("minecraft:experience_orb", NbtCompound::default());
    let mut mesh = empty_mesh(&scene);
    append(&scene, &assets(dir.path()), &mut mesh, &Default::default()).unwrap();
    assert!(mesh.diagnostics.is_empty(), "{:?}", mesh.diagnostics);
    assert_eq!(mesh.statistics.quads, 1);
    let q = &mesh.pages[0].quads[0];
    assert_eq!(
        mesh.textures.get(q.texture).unwrap().rgba,
        [19, 29, 39, 255]
    );
    assert_eq!(q.uvs, [[0, 1024], [1024, 1024], [1024, 0], [0, 0]]);
    assert_eq!(q.billboard, blockscope_mesh::BillboardMode::Center);
    let expected = [
        0.5,
        0.2 + 0.175 * 0.53125 * 30.0f32.to_radians().cos(),
        0.5 - 0.175 * 0.53125 * 0.5,
    ];
    for (actual, expected) in centroid(&mesh).into_iter().zip(expected) {
        assert!((actual - expected).abs() < 1e-5);
    }
}
#[test]
fn painting_display_reuses_saved_motive_front_and_back_materials() {
    let dir = tempfile::tempdir().unwrap();
    write_png(dir.path(), "painting/kebab", 1, 1, &[71, 72, 73, 255]);
    write_png(dir.path(), "painting/back", 1, 1, &[81, 82, 83, 255]);
    let mut data = NbtCompound::default();
    data.insert("variant".into(), NbtValue::String("minecraft:kebab".into()));
    let scene = nested("minecraft:painting", data);
    let mut mesh = empty_mesh(&scene);
    append(&scene, &assets(dir.path()), &mut mesh, &Default::default()).unwrap();
    assert!(mesh.diagnostics.is_empty(), "{:?}", mesh.diagnostics);
    assert_eq!(mesh.statistics.quads, 6);
    assert_eq!(mesh.textures.len(), 2);
    let q = &mesh.pages[0].quads;
    assert_eq!(
        mesh.textures.get(q[0].texture).unwrap().rgba,
        [71, 72, 73, 255]
    );
    assert_eq!(
        mesh.textures.get(q[1].texture).unwrap().rgba,
        [81, 82, 83, 255]
    );
}
#[test]
fn internal_text_display_prepares_custom_font_before_immutable_build() {
    let dir = tempfile::tempdir().unwrap();
    write_json(
        dir.path(),
        "assets/minecraft/font/default.json",
        r#"{"providers":[{"type":"space","advances":{" ":4}}]}"#,
    );
    write_json(
        dir.path(),
        "assets/minecraft/font/alt.json",
        r#"{"providers":[{"type":"bitmap","file":"minecraft:font/alt.png","ascent":7,"height":8,"chars":["A"]}]}"#,
    );
    write_png(dir.path(), "font/alt", 8, 8, &[255; 8 * 8 * 4]);
    let mut data = NbtCompound::default();
    data.insert(
        "text".into(),
        NbtValue::String(r#"{"text":"A","font":"minecraft:alt","color":"red"}"#.into()),
    );
    let scene = nested("minecraft:text_display", data);
    let source = assets(dir.path());
    let mut text = TextRenderer::open(source.fork().unwrap()).unwrap();
    crate::prepare_sign_fonts(&scene, &mut text);
    let items = ItemRenderer::open(source.fork().unwrap()).unwrap();
    let mut mesh = empty_mesh(&scene);
    append_block_entity_details(
        &scene,
        &source,
        &items.snapshot(),
        Some(&text.snapshot()),
        &mut mesh,
        &Default::default(),
    )
    .unwrap();
    assert!(mesh.diagnostics.is_empty(), "{:?}", mesh.diagnostics);
    assert_eq!(mesh.statistics.quads, 1);
    let q = &mesh.pages[0].quads[0];
    assert_eq!(q.color, [255, 85, 85, 255]);
    assert_eq!(mesh.textures.get(q.texture).unwrap().width, 8);
}
#[test]
fn root_only_spawner_dispatch_does_not_render_or_diagnose_passenger_bodies() {
    let dir = tempfile::tempdir().unwrap();
    write_png(
        dir.path(),
        "entity/creeper/creeper",
        1,
        1,
        &[31, 41, 59, 255],
    );
    let mut child = NbtCompound::default();
    child.insert("id".into(), NbtValue::String("minecraft:pig".into()));
    let mut root = NbtCompound::default();
    root.insert(
        "Passengers".into(),
        NbtValue::List(NbtList::new(
            NbtTagType::Compound,
            vec![NbtValue::Compound(child)],
        )),
    );
    let scene = nested("minecraft:creeper", root);
    let mut mesh = empty_mesh(&scene);
    append(&scene, &assets(dir.path()), &mut mesh, &Default::default()).unwrap();
    assert!(mesh.diagnostics.is_empty(), "{:?}", mesh.diagnostics);
    assert_eq!(mesh.statistics.quads, 36);
    assert_eq!(mesh.textures.len(), 1);
}
fn chest_region(origin: [i64; 3], kind: &str, facing: &str) -> Region {
    let mut state = BlockStateKey::simple("minecraft:chest");
    state.properties.insert("type".into(), kind.into());
    state.properties.insert("facing".into(), facing.into());
    Region {
        name: format!("half-{origin:?}"),
        origin,
        size: [1; 3],
        data_version: 4903,
        palette: vec![state],
        states: PackedIndices::from_values(1, &[0]).unwrap(),
        block_entities: vec![BlockEntity {
            id: "minecraft:chest".into(),
            local_pos: [0; 3],
            data: NbtCompound::default(),
        }],
        entities: vec![],
        pending_fluid_tick_count: 0,
        pending_block_tick_count: 0,
    }
}
#[test]
fn double_chest_validation_resolves_four_directions_across_regions_without_geometry() {
    let dir = tempfile::tempdir().unwrap();
    for (facing, neighbor) in [
        ("north", [1, 0, 0]),
        ("south", [-1, 0, 0]),
        ("east", [0, 0, 1]),
        ("west", [0, 0, -1]),
    ] {
        let scene = Scene::new(
            Default::default(),
            vec![
                chest_region([0; 3], "left", facing),
                chest_region(neighbor, "right", facing),
            ],
            vec![],
        )
        .unwrap();
        let mut mesh = empty_mesh(&scene);
        assert!(
            append(&scene, &assets(dir.path()), &mut mesh, &Default::default())
                .unwrap()
                .is_empty()
        );
        assert!(
            mesh.diagnostics.is_empty(),
            "{facing}: {:?}",
            mesh.diagnostics
        );
        assert!(mesh.pages.is_empty());
        assert_eq!(mesh.statistics.rendered_block_entities, 0);
    }
}
#[test]
fn missing_or_incompatible_double_chest_neighbor_only_adds_specific_diagnostic() {
    let dir = tempfile::tempdir().unwrap();
    let scene = Scene::new(
        Default::default(),
        vec![chest_region([0; 3], "left", "north")],
        vec![],
    )
    .unwrap();
    let mut mesh = empty_mesh(&scene);
    append(&scene, &assets(dir.path()), &mut mesh, &Default::default()).unwrap();
    assert_eq!(mesh.diagnostics[0].code, MISSING_CONTEXT);
    assert!(mesh.pages.is_empty());
    let scene = Scene::new(
        Default::default(),
        vec![
            chest_region([0; 3], "left", "north"),
            chest_region([1, 0, 0], "left", "north"),
        ],
        vec![],
    )
    .unwrap();
    let mut mesh = empty_mesh(&scene);
    append(&scene, &assets(dir.path()), &mut mesh, &Default::default()).unwrap();
    assert_eq!(mesh.diagnostics[0].code, INVALID_STATE);
    assert!(mesh.pages.is_empty());
}

#[test]
fn copper_double_chest_uses_exact_block_and_opposite_half_in_adjacent_regions() {
    let half = |block: &str, origin, kind| {
        let mut region = chest_region(origin, kind, "north");
        region.palette[0].name = block.into();
        region
    };
    let left = half("minecraft:copper_chest", [0; 3], "left");
    let right = half("minecraft:copper_chest", [1, 0, 0], "right");
    let waxed = half("minecraft:waxed_oxidized_copper_chest", [1, 0, 0], "right");
    for (regions, expected) in [
        (vec![left.clone()], vec![MISSING_CONTEXT]),
        (vec![waxed.clone()], vec![MISSING_CONTEXT]),
        (vec![left.clone(), right], vec![]),
        (vec![left, waxed], vec![INVALID_STATE, INVALID_STATE]),
    ] {
        let scene = Scene::new(Default::default(), regions, vec![]).unwrap();
        let mut mesh = empty_mesh(&scene);
        let replacements =
            append(&scene, &AssetSource::new(), &mut mesh, &Default::default()).unwrap();
        assert_eq!(
            mesh.diagnostics.iter().map(|d| d.code).collect::<Vec<_>>(),
            expected,
            "{:?}",
            scene.regions
        );
        assert!(mesh.pages.is_empty());
        assert!(replacements.is_empty());
    }
}
#[test]
fn double_chest_partner_lookup_honors_later_overlapping_air_region() {
    let dir = tempfile::tempdir().unwrap();
    let mut air = chest_region([1, 0, 0], "single", "north");
    air.palette[0] = BlockStateKey::simple("minecraft:air");
    air.block_entities.clear();
    let scene = Scene::new(
        Default::default(),
        vec![
            chest_region([0; 3], "left", "north"),
            chest_region([1, 0, 0], "right", "north"),
            air,
        ],
        vec![],
    )
    .unwrap();
    let mut mesh = empty_mesh(&scene);
    append(&scene, &assets(dir.path()), &mut mesh, &Default::default()).unwrap();
    assert_eq!(mesh.diagnostics[0].code, INVALID_STATE);
    assert!(mesh.pages.is_empty());
}

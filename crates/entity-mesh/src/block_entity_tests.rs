use super::*;
use blockscope_item::ItemRenderer;
use blockscope_nbt::{NbtList, NbtTagType};
use blockscope_scene::{BlockEntity, BlockStateKey, PackedIndices, Region};
use std::fs;
use std::path::Path;

pub(super) fn stack(id: &str, count: i32, slot: i8) -> NbtValue {
    let mut data = NbtCompound::default();
    data.insert("id".into(), NbtValue::String(id.into()));
    data.insert("count".into(), NbtValue::Int(count));
    data.insert("Slot".into(), NbtValue::Byte(slot));
    NbtValue::Compound(data)
}
pub(super) fn scene(name: &str, data: NbtCompound) -> Scene {
    Scene::new(
        Default::default(),
        vec![Region {
            name: "details".into(),
            origin: [0; 3],
            size: [1; 3],
            data_version: 4671,
            palette: vec![BlockStateKey::simple(name)],
            states: PackedIndices::from_values(1, &[0]).unwrap(),
            block_entities: vec![BlockEntity {
                // These detail tests construct payloads without an explicit ID.
                id: "unknown".into(),
                local_pos: [0; 3],
                data,
            }],
            entities: vec![],
            pending_fluid_tick_count: 0,
            pending_block_tick_count: 0,
        }],
        vec![],
    )
    .unwrap()
}
pub(super) fn list(values: Vec<NbtValue>, tag: NbtTagType) -> NbtValue {
    NbtValue::List(NbtList::new(tag, values))
}
pub(super) fn write_png(root: &Path, path: &str, width: u32, height: u32, rgba: &[u8]) {
    let path = root.join(format!("assets/minecraft/textures/{path}.png"));
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let mut encoder = png::Encoder::new(fs::File::create(path).unwrap(), width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(rgba).unwrap();
    writer.finish().unwrap();
}
pub(super) fn write_json(root: &Path, path: &str, content: &str) {
    let path = root.join(path);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, content).unwrap();
}
pub(super) fn assets(root: &Path) -> AssetSource {
    let mut source = AssetSource::new();
    source.add_dir(root).unwrap();
    source
}
pub(super) fn empty_mesh(scene: &Scene) -> EntityMesh {
    EntityMesh {
        pages: vec![],
        textures: TextureSet::new(),
        statistics: Default::default(),
        bounds: scene.bounds,
        diagnostics: vec![],
    }
}
pub(super) fn append(
    scene: &Scene,
    source: &AssetSource,
    mesh: &mut EntityMesh,
    limits: &EntityMeshLimits,
) -> Result<BTreeSet<[i64; 3]>, EntityMeshError> {
    let mut renderer = ItemRenderer::open(source.fork().unwrap()).unwrap();
    for (stack, version) in collect_block_entity_item_stacks(scene) {
        renderer.prepare(&stack, version);
    }
    append_block_entity_details(scene, source, &renderer.snapshot(), None, mesh, limits)
}
pub(super) fn pattern(name: &str, color: &str) -> NbtValue {
    let mut layer = NbtCompound::default();
    layer.insert("pattern".into(), NbtValue::String(name.into()));
    layer.insert("color".into(), NbtValue::String(color.into()));
    NbtValue::Compound(layer)
}
pub(super) fn item_pack(root: &Path) {
    write_png(root, "item/witness", 1, 1, &[11, 22, 33, 255]);
    write_json(
        root,
        "assets/minecraft/items/witness.json",
        r#"{"model":{"type":"minecraft:model","model":"minecraft:item/witness"}}"#,
    );
    write_json(
        root,
        "assets/minecraft/models/item/witness.json",
        r##"{
        "textures":{"all":"minecraft:item/witness"},
        "elements":[{"from":[0,0,0],"to":[16,16,16],"faces":{
            "north":{"texture":"#all"},"south":{"texture":"#all"},
            "east":{"texture":"#all"},"west":{"texture":"#all"},
            "up":{"texture":"#all"},"down":{"texture":"#all"}}}]
    }"##,
    );
}

#[test]
fn portal_surface_diagnostics_distinguish_missing_assets_limits_and_gateway_beams() {
    use crate::{ScenePreparationOptions, prepare_scene_mesh};
    use blockscope_material::MaterialSet;
    use blockscope_mesh::MeshLimits;

    let pack = tempfile::tempdir().unwrap();
    write_png(pack.path(), "environment/end_sky", 1, 1, &[1, 2, 3, 0]);
    let portal = scene("minecraft:end_portal", NbtCompound::default());
    let missing = MaterialSet::open(assets(pack.path())).unwrap();
    let result = prepare_scene_mesh(
        &portal,
        Some(&missing),
        &MeshLimits::default(),
        Default::default(),
        None,
    )
    .unwrap();
    assert_eq!(result.report.diagnostics.len(), 1);
    assert_eq!(result.report.diagnostics[0].code, MISSING_TEXTURE);
    assert!(
        result.report.diagnostics[0]
            .message
            .contains("entity/end_portal")
    );
    assert_eq!(result.mesh.statistics.quads, 2);

    write_png(
        pack.path(),
        "entity/end_portal/end_portal",
        1,
        1,
        &[4, 5, 6, 0],
    );
    let materials = MaterialSet::open(assets(pack.path())).unwrap();
    let limits = MeshLimits::default();
    let mut options = ScenePreparationOptions {
        max_texture_bytes: 7,
        ..Default::default()
    };
    let error = prepare_scene_mesh(&portal, Some(&materials), &limits, options, None)
        .err()
        .unwrap();
    assert_eq!(error.code, "ASSET_LIMIT");
    options.max_texture_bytes = 8;
    let result = prepare_scene_mesh(&portal, Some(&materials), &limits, options, None).unwrap();
    assert!(result.report.diagnostics.is_empty());
    assert!(result.report.resources.missing_texture_paths.is_empty());
    assert_eq!(result.textures.bytes(), 8);
    let q = &result.mesh.pages[0].quads[0];
    assert_eq!(result.textures.portal_effect(q.texture).unwrap().layers, 15);

    let gateway = scene("minecraft:end_gateway", NbtCompound::default());
    let result = prepare_scene_mesh(&gateway, Some(&materials), &limits, options, None).unwrap();
    assert_eq!(result.report.diagnostics.len(), 1);
    assert_eq!(result.report.diagnostics[0].code, MISSING_CONTEXT);
    assert!(result.report.diagnostics[0].message.contains("beam"));

    let mut no_record = portal;
    no_record.regions[0].block_entities.clear();
    let result = prepare_scene_mesh(&no_record, Some(&materials), &limits, options, None).unwrap();
    assert_eq!(result.mesh.statistics.quads, 2);
    assert!(result.mesh.pages[0].quads.iter().all(|q| {
        result
            .textures
            .portal_effect(q.texture)
            .is_some_and(|effect| effect.layers == 15)
    }));

    let mut hidden_gateway = gateway.regions[0].clone();
    hidden_gateway.name = "hidden_gateway".into();
    let mut cover = scene("minecraft:stone", NbtCompound::default())
        .regions
        .remove(0);
    cover.name = "cover".into();
    cover.block_entities.clear();
    let mut visible_portal = no_record.regions[0].clone();
    visible_portal.origin[0] = 2;
    let overlap = Scene::new(
        Default::default(),
        vec![hidden_gateway, cover, visible_portal],
        vec![],
    )
    .unwrap();
    let result = prepare_scene_mesh(&overlap, Some(&materials), &limits, options, None)
        .unwrap_or_else(|error| {
            panic!("the hidden gateway must reuse the 8-byte portal inputs: {error}")
        });
    assert_eq!(result.textures.bytes(), 8);
    assert_eq!(result.mesh.statistics.quads, 8);
    assert_eq!(result.report.entities.block_entities, 1);
    assert_eq!(result.report.entities.rendered_block_entities, 0);
    assert_eq!(result.report.diagnostics.len(), 1);
    assert_eq!(result.report.diagnostics[0].region, "hidden_gateway");
    assert_eq!(result.report.diagnostics[0].code, MISSING_CONTEXT);
}

#[test]
fn gateway_beam_diagnostics_follow_verified_saved_age() {
    use crate::prepare_scene_mesh;
    use blockscope_material::MaterialSet;
    use blockscope_mesh::MeshLimits;

    let pack = tempfile::tempdir().unwrap();
    write_png(pack.path(), "environment/end_sky", 1, 1, &[1, 2, 3, 0]);
    write_png(
        pack.path(),
        "entity/end_portal/end_portal",
        1,
        1,
        &[4, 5, 6, 0],
    );
    let materials = MaterialSet::open(assets(pack.path())).unwrap();
    let limits = MeshLimits::default();
    for (version, age, expected_code) in [
        (4903, Some(NbtValue::Long(199)), Some(MISSING_CONTEXT)),
        (4903, Some(NbtValue::Long(200)), None),
        (3463, Some(NbtValue::Long(200)), None),
        (5023, Some(NbtValue::Long(600)), None),
        (4903, None, Some(MISSING_CONTEXT)),
        (4903, Some(NbtValue::Int(200)), Some(INVALID_STATE)),
        (
            4903,
            Some(NbtValue::String("200".into())),
            Some(INVALID_STATE),
        ),
        (0, Some(NbtValue::Long(200)), Some(MISSING_CONTEXT)),
        (4904, Some(NbtValue::Long(200)), Some(MISSING_CONTEXT)),
    ] {
        let mut data = NbtCompound::default();
        if let Some(age) = &age {
            data.insert("Age".into(), age.clone());
        }
        let mut gateway = scene("minecraft:end_gateway", data);
        gateway.regions[0].data_version = version;
        let result = prepare_scene_mesh(
            &gateway,
            Some(&materials),
            &limits,
            Default::default(),
            None,
        )
        .unwrap();
        let codes: Vec<_> = result
            .report
            .diagnostics
            .iter()
            .map(|entry| entry.code)
            .collect();
        assert_eq!(
            codes,
            expected_code.as_slice(),
            "gateway DataVersion {version}, Age {age:?}",
        );
    }
}

#[test]
fn visible_slots_exclude_air_zero_negative_and_out_of_range() {
    let mut data = NbtCompound::default();
    data.insert(
        "Items".into(),
        NbtValue::List(NbtList {
            element_type: NbtTagType::Compound,
            values: vec![
                stack("minecraft:apple", 1, 0),
                stack("minecraft:air", 1, 1),
                stack("minecraft:diamond", 0, 2),
                stack("minecraft:coal", -1, 3),
                stack("minecraft:gold_ingot", 1, 7),
            ],
        }),
    );
    let scene = scene("minecraft:campfire", data);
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
fn hidden_container_inventory_is_never_prepared() {
    let mut data = NbtCompound::default();
    data.insert(
        "Items".into(),
        NbtValue::List(NbtList {
            element_type: NbtTagType::Compound,
            values: vec![stack("minecraft:diamond", 1, 0)],
        }),
    );
    let scene = scene("minecraft:chest", data);
    assert!(collect_block_entity_item_stacks(&scene).is_empty());
    assert!(!has_block_entity_details(&scene));
}

#[test]
fn rejected_block_entities_report_location_without_preparing_items_or_replacing_base() {
    let dir = tempfile::tempdir().unwrap();
    item_pack(dir.path());
    let mut data = NbtCompound::default();
    data.insert(
        "Items".into(),
        list(vec![stack("minecraft:witness", 1, 0)], NbtTagType::Compound),
    );
    for (name, id, expected) in [
        (
            "minecraft:campfire",
            "minecraft:bell",
            "ENTITY_MESH_BLOCK_ENTITY_MISMATCH",
        ),
        (
            "minecraft:campfire",
            "minecraft:unknown_id",
            "ENTITY_MESH_UNKNOWN_BLOCK_ENTITY",
        ),
        (
            "minecraft:stone",
            "minecraft:unknown_id",
            "ENTITY_MESH_UNKNOWN_BLOCK_ENTITY",
        ),
    ] {
        let mut scene = scene(name, data.clone());
        scene.regions[0].block_entities[0].id = id.into();
        let mut mesh = empty_mesh(&scene);
        let replacements = append(
            &scene,
            &assets(dir.path()),
            &mut mesh,
            &EntityMeshLimits::default(),
        )
        .unwrap();
        assert_eq!(
            mesh.diagnostics.iter().map(|d| d.code).collect::<Vec<_>>(),
            [expected],
            "{id} on {name}"
        );
        let diagnostic = &mesh.diagnostics[0];
        assert_eq!(diagnostic.entity_id, id);
        assert_eq!(diagnostic.region, "details");
        assert_eq!(diagnostic.entity_index, 0);
        assert!(diagnostic.message.contains("[0, 0, 0]"));
        assert!(collect_block_entity_item_stacks(&scene).is_empty());
        assert!(replacements.is_empty());
        assert!(mesh.pages.is_empty());
        assert!(mesh.textures.is_empty());
    }
}
#[test]
fn buried_brushable_item_is_not_exposed_even_with_fabricated_animation_fields() {
    let mut data = NbtCompound::default();
    data.insert("item".into(), stack("minecraft:diamond", 1, 0));
    data.insert("brush_count".into(), NbtValue::Int(9));
    data.insert("hit_direction".into(), NbtValue::String("north".into()));
    assert!(collect_block_entity_item_stacks(&scene("minecraft:suspicious_sand", data)).is_empty());
}
#[test]
fn duplicate_saved_slots_use_last_value_like_container_loading() {
    let mut data = NbtCompound::default();
    data.insert(
        "Items".into(),
        NbtValue::List(NbtList {
            element_type: NbtTagType::Compound,
            values: vec![
                stack("minecraft:apple", 1, 0),
                stack("minecraft:carrot", 1, 0),
            ],
        }),
    );
    let stacks = collect_block_entity_item_stacks(&scene("minecraft:campfire", data));
    assert_eq!(stacks[0].0.id, "minecraft:carrot");
    assert_eq!(stacks.len(), 1);
}

#[test]
fn block_entity_ids_follow_vanilla_block_owners_and_saved_versions() {
    let dispatch = |block, id: &str, version, explicit| {
        let mut data = NbtCompound::default();
        if explicit {
            data.insert("id".into(), NbtValue::String(id.into()));
        }
        let mut scene = scene(block, data);
        let region = &mut scene.regions[0];
        region.block_entities[0].id = id.into();
        dispatch_state(region, &region.block_entities[0], version)
            .map(|state| state.is_some())
            .map_err(|(code, _)| code)
    };
    for (block, id, version) in [
        ("minecraft:soul_campfire", "campfire", 5023),
        (
            "minecraft:waxed_oxidized_copper_chest",
            "minecraft:chest",
            5023,
        ),
        (
            "minecraft:poplar_wall_hanging_sign",
            "minecraft:hanging_sign",
            5023,
        ),
        ("minecraft:oak_wall_sign", "minecraft:sign", 3463),
        ("minecraft:oak_sign", "Sign", 500),
        ("minecraft:red_bed", "minecraft:bed", 4790),
    ] {
        assert_eq!(
            dispatch(block, id, version, true),
            Ok(true),
            "{id} on {block}"
        );
    }
    assert_eq!(
        dispatch("minecraft:red_bed", "minecraft:bed", 4903, true),
        Err(UNKNOWN_BLOCK_ENTITY)
    );
    assert_eq!(
        dispatch("minecraft:trapped_chest", "minecraft:chest", 5023, true),
        Err(BLOCK_ENTITY_MISMATCH)
    );
    assert_eq!(
        dispatch("minecraft:stone_head", "minecraft:skull", 5023, true),
        Err(BLOCK_ENTITY_MISMATCH)
    );
    assert_eq!(
        dispatch("minecraft:oak_sign", "unknown", 3463, false),
        Ok(true)
    );
    assert_eq!(
        dispatch("minecraft:oak_sign", "unknown", 3463, true),
        Err(UNKNOWN_BLOCK_ENTITY)
    );
}

#[test]
fn banner_order_color_uv_and_alpha_reach_final_mesh_without_base_duplicates() {
    let dir = tempfile::tempdir().unwrap();
    write_png(
        dir.path(),
        "entity/banner/stripe_bottom",
        2,
        1,
        &[255, 255, 255, 0, 255, 255, 255, 255],
    );
    write_png(
        dir.path(),
        "entity/banner/border",
        1,
        1,
        &[255, 255, 255, 255],
    );
    let mut data = NbtCompound::default();
    data.insert(
        "patterns".into(),
        list(
            vec![
                pattern("minecraft:stripe_bottom", "red"),
                pattern("minecraft:border", "blue"),
                pattern("minecraft:stripe_bottom", "green"),
            ],
            NbtTagType::Compound,
        ),
    );
    let scene = scene("minecraft:white_banner", data);
    let mut mesh = empty_mesh(&scene);
    let replacements = append(&scene, &assets(dir.path()), &mut mesh, &Default::default()).unwrap();
    assert!(replacements.is_empty());
    assert_eq!(mesh.statistics.block_entities, 1);
    assert_eq!(mesh.statistics.rendered_block_entities, 1);
    let geometry = blockscope_mesh::block_entity_geometry(&scene.regions[0].palette[0]).unwrap();
    let cloth: Vec<_> = geometry
        .model
        .quads
        .iter()
        .filter(|q| q.texture == 1)
        .collect();
    let quads: Vec<_> = mesh.pages.iter().flat_map(|p| &p.quads).collect();
    assert_eq!(quads.len(), cloth.len() * 3);
    for (index, color) in [
        [0xB0, 0x2E, 0x26, 255],
        [0x3C, 0x44, 0xAA, 255],
        [0x5E, 0x7C, 0x16, 255],
    ]
    .into_iter()
    .enumerate()
    {
        for (q, base) in quads[index * cloth.len()..(index + 1) * cloth.len()]
            .iter()
            .zip(&cloth)
        {
            assert_eq!(q.color, color);
            assert_eq!(q.layer, RenderLayer::Cutout);
            assert_eq!(q.uvs[0], blockscope_mesh::encode_uv(base.uv[0]));
        }
    }
    assert_eq!(quads[0].texture, quads[cloth.len() * 2].texture);
    assert_ne!(quads[0].texture, quads[cloth.len()].texture);
    assert_eq!(mesh.textures.get(quads[0].texture).unwrap().rgba[3], 0);
    assert_eq!(mesh.textures.len(), 2);
}

#[test]
fn pot_saved_slot_order_selects_four_independent_oriented_surfaces() {
    let dir = tempfile::tempdir().unwrap();
    let mut data = NbtCompound::default();
    let names = ["angler", "archer", "arms_up", "blade"];
    let mut values = Vec::new();
    for (index, name) in names.iter().enumerate() {
        write_png(
            dir.path(),
            &format!("entity/decorated_pot/{name}_pottery_pattern"),
            1,
            1,
            &[index as u8, 17, 29, 255],
        );
        values.push(NbtValue::String(format!("minecraft:{name}_pottery_sherd")));
    }
    data.insert("sherds".into(), list(values, NbtTagType::String));
    let scene = scene("minecraft:decorated_pot", data);
    let mut mesh = empty_mesh(&scene);
    append(&scene, &assets(dir.path()), &mut mesh, &Default::default()).unwrap();
    let quads: Vec<_> = mesh.pages.iter().flat_map(|p| &p.quads).collect();
    assert_eq!(quads.len(), 4);
    let normals: Vec<_> = mesh
        .pages
        .iter()
        .flat_map(|p| p.quads.iter().map(|q| q.normal(p)))
        .collect();
    assert_eq!(normals.iter().filter(|n| n[0] != 0.0).count(), 2);
    assert_eq!(normals.iter().filter(|n| n[2] != 0.0).count(), 2);
    for (index, q) in quads.iter().enumerate() {
        assert_eq!(mesh.textures.get(q.texture).unwrap().rgba[0], index as u8);
        assert!(
            q.uvs
                .iter()
                .all(|uv| uv[0] > 0 && uv[0] < blockscope_mesh::UV_SCALE as i16)
        );
    }
}

#[test]
fn offline_profile_resource_overrides_default_and_claims_only_complete_base() {
    let dir = tempfile::tempdir().unwrap();
    write_png(dir.path(), "entity/witness_skin", 1, 1, &[12, 34, 56, 128]);
    let mut profile = NbtCompound::default();
    profile.insert(
        "texture".into(),
        NbtValue::String("minecraft:entity/witness_skin".into()),
    );
    let mut data = NbtCompound::default();
    data.insert("profile".into(), NbtValue::Compound(profile));
    let scene = scene("minecraft:player_head", data);
    let mut mesh = empty_mesh(&scene);
    assert_eq!(
        append(&scene, &assets(dir.path()), &mut mesh, &Default::default()).unwrap(),
        BTreeSet::from([[0; 3]])
    );
    assert!(mesh.diagnostics.is_empty());
    for quad in mesh.pages.iter().flat_map(|p| &p.quads) {
        assert_eq!(quad.layer, RenderLayer::Translucent);
        assert_eq!(
            mesh.textures.get(quad.texture).unwrap().rgba,
            [12, 34, 56, 128]
        );
    }
    assert_eq!(
        mesh.pages[0].quads.len(),
        blockscope_mesh::block_entity_geometry(&scene.regions[0].palette[0])
            .unwrap()
            .model
            .quads
            .len()
    );
}

#[test]
fn remote_or_traversing_profile_is_never_read_and_has_deterministic_default() {
    let dir = tempfile::tempdir().unwrap();
    write_png(
        dir.path(),
        "entity/player/slim/alex",
        1,
        1,
        &[91, 92, 93, 255],
    );
    let mut profile = NbtCompound::default();
    profile.insert("id".into(), NbtValue::IntArray(vec![0; 4]));
    profile.insert(
        "texture".into(),
        NbtValue::String("https://example.invalid/private.png".into()),
    );
    let mut data = NbtCompound::default();
    data.insert("profile".into(), NbtValue::Compound(profile));
    let mut scene = scene("minecraft:player_head", data);
    for path in [
        "https://example.invalid/private.png",
        "minecraft:../../private",
        "C:\\private\\skin.png",
    ] {
        if let Some(NbtValue::Compound(profile)) = scene.regions[0].block_entities[0]
            .data
            .entries
            .get_mut("profile")
        {
            profile.insert("texture".into(), NbtValue::String(path.into()));
        }
        let mut mesh = empty_mesh(&scene);
        append(&scene, &assets(dir.path()), &mut mesh, &Default::default()).unwrap();
        assert_eq!(mesh.diagnostics[0].code, UNAVAILABLE_PROFILE);
        assert_eq!(
            mesh.textures
                .get(mesh.pages[0].quads[0].texture)
                .unwrap()
                .rgba,
            [91, 92, 93, 255]
        );
    }
}

#[test]
fn campfire_visible_item_uses_fixed_context_and_vanilla_slot_transform() {
    let dir = tempfile::tempdir().unwrap();
    item_pack(dir.path());
    let mut data = NbtCompound::default();
    data.insert(
        "Items".into(),
        list(vec![stack("minecraft:witness", 1, 0)], NbtTagType::Compound),
    );
    let scene = scene("minecraft:campfire", data);
    let mut mesh = empty_mesh(&scene);
    append(&scene, &assets(dir.path()), &mut mesh, &Default::default()).unwrap();
    assert!(mesh.diagnostics.is_empty(), "{:?}", mesh.diagnostics);
    let points: Vec<_> = mesh
        .pages
        .iter()
        .flat_map(|p| p.quads.iter().flat_map(|q| q.positions(p)))
        .collect();
    for axis in [0, 2] {
        assert!(
            (points.iter().map(|p| p[axis]).fold(f32::INFINITY, f32::min) - 0.625).abs() < 1e-6
        );
        assert!(
            (points
                .iter()
                .map(|p| p[axis])
                .fold(f32::NEG_INFINITY, f32::max)
                - 1.0)
                .abs()
                < 1e-6
        );
    }
    assert!((points.iter().map(|p| p[1]).fold(f32::INFINITY, f32::min) - 0.26171875).abs() < 1e-6);
    assert!(
        mesh.pages.iter().flat_map(|p| &p.quads).all(|q| mesh
            .textures
            .get(q.texture)
            .unwrap()
            .rgba
            == [11, 22, 33, 255])
    );
}

#[test]
fn missing_item_and_unknown_pattern_remain_distinct_from_legal_empty_slots() {
    let dir = tempfile::tempdir().unwrap();
    let mut data = NbtCompound::default();
    data.insert(
        "patterns".into(),
        list(
            vec![pattern("minecraft:unknown_private_pattern", "red")],
            NbtTagType::Compound,
        ),
    );
    let scene = scene("minecraft:white_banner", data);
    let mut mesh = empty_mesh(&scene);
    append(&scene, &assets(dir.path()), &mut mesh, &Default::default()).unwrap();
    assert!(mesh.pages.is_empty());
    assert_eq!(mesh.diagnostics[0].code, UNKNOWN_PATTERN);
    let mut data = NbtCompound::default();
    data.insert(
        "Items".into(),
        list(
            vec![stack("minecraft:unavailable", 1, 0)],
            NbtTagType::Compound,
        ),
    );
    let scene = self::scene("minecraft:campfire", data);
    let mut mesh = empty_mesh(&scene);
    append(&scene, &assets(dir.path()), &mut mesh, &Default::default()).unwrap();
    assert_eq!(mesh.diagnostics[0].code, MISSING_ITEM);
}

#[test]
fn detail_failure_preserves_existing_mesh_and_enforces_cumulative_budgets() {
    let dir = tempfile::tempdir().unwrap();
    write_png(dir.path(), "entity/banner/border", 1, 1, &[255; 4]);
    let mut data = NbtCompound::default();
    data.insert(
        "patterns".into(),
        list(
            vec![pattern("minecraft:border", "red")],
            NbtTagType::Compound,
        ),
    );
    let scene = scene("minecraft:white_banner", data);
    let source = assets(dir.path());
    let mut mesh = empty_mesh(&scene);
    append(&scene, &source, &mut mesh, &Default::default()).unwrap();
    let before = mesh.pages[0].quads.len();
    let texture_count = mesh.textures.len();
    for limits in [
        EntityMeshLimits {
            max_quads: before,
            ..Default::default()
        },
        EntityMeshLimits {
            max_vertices: before * 4,
            ..Default::default()
        },
        EntityMeshLimits {
            max_pages: 1,
            ..Default::default()
        },
    ] {
        assert!(append(&scene, &source, &mut mesh, &limits).is_err());
        assert_eq!(mesh.pages[0].quads.len(), before);
        assert_eq!(mesh.pages.len(), 1);
        assert_eq!(mesh.textures.len(), texture_count);
    }
}

#[test]
fn nested_spawner_entity_input_fails_before_preparing_resources() {
    let mut saved = NbtCompound::default();
    saved.insert("id".into(), NbtValue::String("minecraft:pig".into()));
    for _ in 0..17 {
        let mut parent = NbtCompound::default();
        parent.insert("id".into(), NbtValue::String("minecraft:pig".into()));
        parent.insert(
            "Passengers".into(),
            list(vec![NbtValue::Compound(saved)], NbtTagType::Compound),
        );
        saved = parent;
    }
    let mut spawn = NbtCompound::default();
    spawn.insert("entity".into(), NbtValue::Compound(saved));
    let mut data = NbtCompound::default();
    data.insert("SpawnData".into(), NbtValue::Compound(spawn));
    let mut scene = scene("minecraft:spawner", data);
    assert!(
        append(
            &scene,
            &AssetSource::new(),
            &mut empty_mesh(&scene),
            &Default::default()
        )
        .is_err()
    );
    scene.regions[0].block_entities[0].id = "minecraft:bell".into();
    let mut mesh = empty_mesh(&scene);
    append(&scene, &AssetSource::new(), &mut mesh, &Default::default()).unwrap();
    assert_eq!(mesh.diagnostics[0].code, BLOCK_ENTITY_MISMATCH);
    assert!(mesh.pages.is_empty());
}

#[test]
fn remote_test_marker_geometry_keeps_page_local_precision_and_page_limits() {
    let mut error = NbtCompound::default();
    error.insert("pos".into(), NbtValue::IntArray(vec![1_000_015, 34, -56]));
    error.insert("text".into(), NbtValue::String("witness".into()));
    let mut data = NbtCompound::default();
    data.insert(
        "errors".into(),
        list(vec![NbtValue::Compound(error)], NbtTagType::Compound),
    );
    let mut scene = scene("minecraft:test_instance_block", data);
    scene.metadata.original_origin = Some([10, 24, -66]);
    let mut mesh = empty_mesh(&scene);
    let limits = EntityMeshLimits {
        max_pages: 1,
        ..Default::default()
    };
    let source = AssetSource::new();
    append(&scene, &source, &mut mesh, &limits).unwrap();
    assert_eq!(mesh.statistics.quads, 6);
    let page = &mesh.pages[0];
    assert!((page.origin[0] - 1_000_000).abs() <= 16);
    let x = page
        .quads
        .iter()
        .flat_map(|quad| quad.positions(page))
        .map(|p| f64::from(p[0]) + f64::from(page.origin[0]) - 1_000_005.0);
    let (min, max) = x.fold((f64::INFINITY, f64::NEG_INFINITY), |(min, max), x| {
        (min.min(x), max.max(x))
    });
    assert!((min - -0.02).abs() < 1e-5 && (max - 1.02).abs() < 1e-5);
    let limits = EntityMeshLimits {
        max_pages: 0,
        ..limits
    };
    let error = append(&scene, &source, &mut empty_mesh(&scene), &limits).unwrap_err();
    assert_eq!(error.code, crate::EntityMeshErrorCode::Limit);

    scene.metadata.original_origin = Some([i32::MIN, 24, -66]);
    let error = append(
        &scene,
        &source,
        &mut empty_mesh(&scene),
        &Default::default(),
    )
    .unwrap_err();
    assert_eq!(error.code, crate::EntityMeshErrorCode::Coordinate);
}

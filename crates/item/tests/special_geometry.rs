use blockscope_item::{
    ItemDisplayContext, ItemMeshKind, ItemRenderContext, ItemRenderer, ItemStack,
};
use blockscope_material::AssetSource;
use blockscope_mesh::{NO_TEXTURE, Rgba};
use blockscope_nbt::{NbtCompound, NbtList, NbtTagType, NbtValue};
use std::{fs, path::Path};

fn text(root: &Path, path: &str, value: &str) {
    let path = root.join(path);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, value).unwrap();
}
fn texture(root: &Path, name: &str) {
    let path = root.join(format!("assets/minecraft/textures/{name}.png"));
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let mut encoder = png::Encoder::new(fs::File::create(path).unwrap(), 64, 64);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder
        .write_header()
        .unwrap()
        .write_image_data(&[255; 64 * 64 * 4])
        .unwrap();
}
fn stack(id: &str, components: NbtCompound) -> ItemStack {
    let mut nbt = NbtCompound::default();
    nbt.insert("id".into(), NbtValue::String(format!("minecraft:{id}")));
    nbt.insert("components".into(), NbtValue::Compound(components));
    ItemStack::from_compound(&nbt).unwrap()
}
fn special(root: &Path, id: &str, options: &str) {
    text(
        root,
        &format!("assets/minecraft/items/{id}.json"),
        &format!(
            r#"{{"model":{{"type":"minecraft:special","base":"item/base","model":{options}}}}}"#
        ),
    );
    text(root, "assets/minecraft/models/item/base.json", "{}");
}
fn renderer(root: &Path) -> ItemRenderer {
    let mut source = AssetSource::new();
    source.add_dir(root).unwrap();
    ItemRenderer::open(source).unwrap()
}
fn close(actual: f32, expected: f32) {
    assert!((actual - expected).abs() < 0.0001, "{actual} != {expected}");
}

#[test]
fn special_chest_emits_atlas_mapped_body_lid_and_latch_in_old_and_modern_formats() {
    let dir = tempfile::tempdir().unwrap();
    special(
        dir.path(),
        "chest",
        r#"{"type":"minecraft:chest","texture":"minecraft:normal"}"#,
    );
    text(
        dir.path(),
        "assets/minecraft/models/item/chest.json",
        r#"{"parent":"builtin/entity"}"#,
    );
    texture(dir.path(), "entity/chest/normal");
    let item = stack("chest", NbtCompound::default());
    let mut renderer = renderer(dir.path());
    for version in [3463, 4189, 4786, 4903] {
        renderer.prepare(&item, version);
    }
    let snapshot = renderer.snapshot();
    for version in [3463, 4189] {
        assert_eq!(
            snapshot.baked_stack_step(&item, version, &ItemRenderContext::default()),
            Some(None)
        );
    }
    for version in [3463, 4189, 4786, 4903] {
        let mesh = snapshot.resolve(&item, version, &ItemRenderContext::default());
        assert_eq!(mesh.kind, ItemMeshKind::Special);
        assert_eq!(mesh.quads.len(), 18);
        assert!(mesh.special.is_none());
        assert_eq!(mesh.diagnostics.missing_special_handlers, 0);
        close(mesh.bounds[0], -7.0 / 16.0);
        close(mesh.bounds[4], 6.0 / 16.0);
        close(mesh.bounds[5], 0.5);
        assert!(
            mesh.quads
                .iter()
                .all(|q| q.texture != NO_TEXTURE && q.cullface.is_none() && !q.shade)
        );
        let body = &mesh.quads[0];
        assert!(body.uv.iter().flatten().all(|v| (0.0..=1.0).contains(v)));
        assert_eq!(snapshot.textures().get(body.texture).unwrap().width, 64);
    }
    text(
        dir.path(),
        "assets/minecraft/models/item/base.json",
        r#"{"parent":"builtin/generated","display":{"ground":{"scale":[0.5,0.5,0.5]}}}"#,
    );
    text(
        dir.path(),
        "assets/minecraft/items/chest.json",
        r#"{"model":{"type":"minecraft:condition","property":"minecraft:using_item",
        "on_true":{"type":"minecraft:special","base":"minecraft:item/base",
            "model":{"type":"minecraft:chest","texture":"normal"}},
        "on_false":{"type":"minecraft:special","base":"minecraft:item/chest",
            "model":{"type":"minecraft:chest","texture":"normal"}}}}"#,
    );
    let mut branched_renderer = self::renderer(dir.path());
    branched_renderer.prepare(&item, 4189);
    let branched = branched_renderer.snapshot();
    assert_eq!(
        branched.baked_stack_step(&item, 4189, &ItemRenderContext::default()),
        Some(None)
    );
    assert_eq!(
        branched.baked_stack_step(
            &item,
            4189,
            &ItemRenderContext {
                using_item: true,
                ..Default::default()
            },
        ),
        Some(Some(0.046875))
    );
}

#[test]
fn builtin_handler_names_cannot_hide_missing_geometry_or_shader_support() {
    let dir = tempfile::tempdir().unwrap();
    special(
        dir.path(),
        "portal",
        r#"{"type":"minecraft:end_cube","effect":"portal"}"#,
    );
    let item = stack("portal", NbtCompound::default());
    let mut renderer = renderer(dir.path());
    renderer.register_special_handler("end_cube");
    renderer.prepare(&item, 4786);
    let mesh = renderer
        .snapshot()
        .resolve(&item, 4786, &ItemRenderContext::default());
    assert!(mesh.quads.is_empty());
    assert_eq!(mesh.special.as_ref().unwrap().kind, "end_cube");
    assert_eq!(mesh.diagnostics.missing_special_handlers, 1);
    assert!(
        mesh.diagnostics
            .special_model_issues
            .iter()
            .any(|issue| issue.contains("projected"))
    );
}

#[test]
fn texture_failure_preserves_exact_chest_geometry_and_missing_asset_diagnostics() {
    let dir = tempfile::tempdir().unwrap();
    special(
        dir.path(),
        "chest",
        r#"{"type":"minecraft:chest","texture":"minecraft:normal"}"#,
    );
    let item = stack("chest", NbtCompound::default());
    let mut renderer = renderer(dir.path());
    renderer.prepare(&item, 4189);
    let mesh = renderer
        .snapshot()
        .resolve(&item, 4189, &ItemRenderContext::default());
    assert_eq!(mesh.quads.len(), 18);
    assert!(mesh.quads.iter().all(|q| q.texture == NO_TEXTURE));
    assert!(mesh.diagnostics.missing_textures > 0);
    assert_eq!(mesh.diagnostics.missing_special_handlers, 0);
}

#[test]
fn shield_uses_real_handle_plate_and_saved_base_pattern_tints() {
    let dir = tempfile::tempdir().unwrap();
    special(dir.path(), "shield", r#"{"type":"minecraft:shield"}"#);
    for path in [
        "entity/shield_base",
        "entity/shield/base",
        "entity/shield/stripe_center",
    ] {
        texture(dir.path(), path);
    }
    let mut pattern = NbtCompound::default();
    pattern.insert(
        "pattern".into(),
        NbtValue::String("minecraft:stripe_center".into()),
    );
    pattern.insert("color".into(), NbtValue::String("red".into()));
    let mut components = NbtCompound::default();
    components.insert(
        "minecraft:base_color".into(),
        NbtValue::String("blue".into()),
    );
    components.insert(
        "minecraft:banner_patterns".into(),
        NbtValue::List(NbtList::new(
            NbtTagType::Compound,
            vec![NbtValue::Compound(pattern)],
        )),
    );
    let item = stack("shield", components);
    let mut renderer = renderer(dir.path());
    renderer.prepare(&item, 4189);
    let mesh = renderer
        .snapshot()
        .resolve(&item, 4189, &ItemRenderContext::default());
    assert_eq!(mesh.quads.len(), 24);
    assert_eq!(
        mesh.quads
            .iter()
            .filter(|q| q.tint == Rgba::rgb(0x3c, 0x44, 0xaa))
            .count(),
        6
    );
    assert_eq!(
        mesh.quads
            .iter()
            .filter(|q| q.tint == Rgba::rgb(0xb0, 0x2e, 0x26))
            .count(),
        6
    );
    close(mesh.bounds[3] - mesh.bounds[0], 12.0 / 16.0);
    close(mesh.bounds[4] - mesh.bounds[1], 22.0 / 16.0);
    close(mesh.bounds[5] - mesh.bounds[2], 7.0 / 16.0);
}

#[test]
fn unsupported_special_version_and_empty_base_assets_are_not_successful_handlers() {
    let dir = tempfile::tempdir().unwrap();
    special(dir.path(), "bell", r#"{"type":"minecraft:bell"}"#);
    let item = stack("bell", NbtCompound::default());
    let mut renderer = renderer(dir.path());
    renderer.prepare(&item, 4189);
    let mesh = renderer
        .snapshot()
        .resolve(&item, 4189, &ItemRenderContext::default());
    assert!(mesh.quads.is_empty());
    assert_eq!(mesh.diagnostics.missing_special_handlers, 1);
    assert!(
        mesh.diagnostics
            .special_model_issues
            .iter()
            .any(|issue| issue.contains("4189"))
    );
}

#[test]
fn trident_has_shaft_crossbar_and_three_distinct_prongs() {
    let dir = tempfile::tempdir().unwrap();
    special(dir.path(), "trident", r#"{"type":"minecraft:trident"}"#);
    texture(dir.path(), "entity/trident");
    let item = stack("trident", NbtCompound::default());
    let mut renderer = renderer(dir.path());
    renderer.prepare(&item, 4189);
    let mesh = renderer
        .snapshot()
        .resolve(&item, 4189, &ItemRenderContext::default());
    assert_eq!(mesh.quads.len(), 30);
    close(mesh.bounds[3] - mesh.bounds[0], 5.0 / 16.0);
    close(mesh.bounds[4] - mesh.bounds[1], 31.0 / 16.0);
    close(mesh.bounds[5] - mesh.bounds[2], 1.0 / 16.0);
    assert_eq!(mesh.diagnostics.missing_special_handlers, 0);
}

#[test]
fn shield_and_trident_choose_atlas_by_version_even_when_both_exist() {
    let dir = tempfile::tempdir().unwrap();
    for (id, old, new) in [
        (
            "shield",
            "entity/shield_base_nopattern",
            "entity/shield/shield_base_nopattern",
        ),
        ("trident", "entity/trident", "entity/trident/trident"),
    ] {
        special(dir.path(), id, &format!(r#"{{"type":"minecraft:{id}"}}"#));
        texture(dir.path(), old);
        let path = dir
            .path()
            .join(format!("assets/minecraft/textures/{new}.png"));
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let mut encoder = png::Encoder::new(fs::File::create(path).unwrap(), 1, 1);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder
            .write_header()
            .unwrap()
            .write_image_data(&[11, 22, 33, 255])
            .unwrap();

        let mut renderer = renderer(dir.path());
        let item = stack(id, NbtCompound::default());
        for version in [4671, 4786, 4903] {
            renderer.prepare(&item, version);
            let snapshot = renderer.snapshot();
            let mesh = snapshot.resolve(&item, version, &ItemRenderContext::default());
            let atlas = snapshot.textures().get(mesh.quads[0].texture).unwrap();
            assert_eq!(
                &atlas.rgba[..4],
                if version == 4671 {
                    &[255; 4]
                } else {
                    &[11, 22, 33, 255]
                },
                "{id} in {version}"
            );
        }
    }
}

#[test]
fn every_static_special_family_emits_its_distinct_local_jar_layer() {
    let dir = tempfile::tempdir().unwrap();
    let cases = [
        (
            "white_banner",
            "banner",
            4189,
            r#","color":"white""#,
            24usize,
            vec!["entity/banner_base", "entity/banner/base"],
        ),
        (
            "red_bed",
            "bed",
            4189,
            r#","texture":"red""#,
            36,
            vec!["entity/bed/red"],
        ),
        ("bell", "bell", 4786, "", 12, vec!["entity/bell/bell_body"]),
        (
            "book",
            "book",
            4786,
            r#","open_angle":90,"page1":0.2,"page2":0.8"#,
            22,
            vec!["entity/enchanting_table_book"],
        ),
        (
            "conduit",
            "conduit",
            4189,
            "",
            6,
            vec!["entity/conduit/base"],
        ),
        (
            "copper_golem_statue",
            "copper_golem_statue",
            4554,
            r#","pose":"standing""#,
            54,
            vec!["entity/copper_golem/copper_golem"],
        ),
        (
            "decorated_pot",
            "decorated_pot",
            4189,
            "",
            20,
            vec![
                "entity/decorated_pot/decorated_pot_base",
                "entity/decorated_pot/decorated_pot_side",
            ],
        ),
        (
            "oak_hanging_sign",
            "hanging_sign",
            4189,
            r#","wood_type":"oak""#,
            8,
            vec!["entity/signs/hanging/oak"],
        ),
        (
            "skeleton_skull",
            "head",
            4189,
            r#","kind":"skeleton""#,
            6,
            vec!["entity/skeleton/skeleton"],
        ),
        (
            "player_head",
            "player_head",
            4435,
            "",
            12,
            vec!["entity/player/slim/steve"],
        ),
        (
            "shield",
            "shield",
            4189,
            "",
            12,
            vec!["entity/shield_base_nopattern"],
        ),
        (
            "shulker_box",
            "shulker_box",
            4189,
            "",
            12,
            vec!["entity/shulker/shulker"],
        ),
        (
            "oak_sign",
            "standing_sign",
            4189,
            r#","wood_type":"oak""#,
            12,
            vec!["entity/signs/oak"],
        ),
    ];
    for (id, kind, _, options, _, textures) in &cases {
        special(
            dir.path(),
            id,
            &format!(r#"{{"type":"minecraft:{kind}"{options}}}"#),
        );
        for path in textures {
            texture(dir.path(), path);
        }
    }
    let mut renderer = renderer(dir.path());
    for (id, _, version, _, _, _) in &cases {
        renderer.prepare(&stack(id, NbtCompound::default()), *version);
    }
    let snapshot = renderer.snapshot();
    for (id, _, version, _, count, _) in cases {
        let mesh = snapshot.resolve(
            &stack(id, NbtCompound::default()),
            version,
            &ItemRenderContext::default(),
        );
        assert_eq!(mesh.quads.len(), count, "{id}");
        assert!(
            mesh.special.is_none(),
            "{id}: {:?}",
            mesh.diagnostics.special_model_issues
        );
        assert!(mesh.quads.iter().all(|q| q.texture != NO_TEXTURE), "{id}");
        assert!(
            mesh.quads.iter().all(|q| q
                .vertices
                .iter()
                .flatten()
                .chain(q.uv.iter().flatten())
                .all(|v| v.is_finite())),
            "{id}"
        );
        assert!(
            mesh.bounds[0] < mesh.bounds[3]
                && mesh.bounds[1] < mesh.bounds[4]
                && mesh.bounds[2] < mesh.bounds[5],
            "{id}"
        );
    }
}

#[test]
fn modern_native_node_transform_precedes_rotated_base_display() {
    let dir = tempfile::tempdir().unwrap();
    text(
        dir.path(),
        "assets/minecraft/models/item/base.json",
        r#"{"display":{"fixed":{"rotation":[0,0,90],"scale":[2,1,1],"translation":[16,0,0]}}}"#,
    );
    text(
        dir.path(),
        "assets/minecraft/items/conduit.json",
        r#"{"model":{"type":"minecraft:special","base":"item/base","model":{"type":"minecraft:conduit"},"transformation":{"translation":[0.5,0.5,0.5]}}}"#,
    );
    texture(dir.path(), "entity/conduit/base");
    let item = stack("conduit", NbtCompound::default());
    let mut renderer = renderer(dir.path());
    renderer.prepare(&item, 4786);
    let mesh = renderer
        .snapshot()
        .resolve(&item, 4786, &ItemRenderContext::default());
    close(mesh.bounds[0], 1.0 - 3.0 / 16.0);
    close(mesh.bounds[3], 1.0 + 3.0 / 16.0);
    close(mesh.bounds[1], -6.0 / 16.0);
    close(mesh.bounds[4], 6.0 / 16.0);
    close(mesh.bounds[2], -3.0 / 16.0);
    close(mesh.bounds[5], 3.0 / 16.0);
    assert!(
        mesh.quads
            .iter()
            .all(|q| q.normal.iter().map(|n| n * n).sum::<f32>() > 0.999)
    );
}

#[test]
fn legacy_pattern_data_affects_cache_identity_and_matches_modern_surfaces() {
    let dir = tempfile::tempdir().unwrap();
    text(
        dir.path(),
        "assets/minecraft/models/item/shield.json",
        r#"{"parent":"builtin/entity"}"#,
    );
    texture(dir.path(), "entity/shield_base");
    texture(dir.path(), "entity/shield/base");
    texture(dir.path(), "entity/shield/stripe_center");
    let old_stack = |color| {
        let mut layer = NbtCompound::default();
        layer.insert("Pattern".into(), NbtValue::String("cs".into()));
        layer.insert("Color".into(), NbtValue::Int(color));
        let mut block = NbtCompound::default();
        block.insert("Base".into(), NbtValue::Int(11));
        block.insert(
            "Patterns".into(),
            NbtValue::List(NbtList::new(
                NbtTagType::Compound,
                vec![NbtValue::Compound(layer)],
            )),
        );
        let mut tag = NbtCompound::default();
        tag.insert("BlockEntityTag".into(), NbtValue::Compound(block));
        let mut item = NbtCompound::default();
        item.insert("id".into(), NbtValue::String("minecraft:shield".into()));
        item.insert("tag".into(), NbtValue::Compound(tag));
        ItemStack::from_compound(&item).unwrap()
    };
    let red = old_stack(14);
    let green = old_stack(13);
    let mut renderer = renderer(dir.path());
    renderer.prepare(&red, 3463);
    renderer.prepare(&green, 3463);
    let snapshot = renderer.snapshot();
    let red = snapshot.resolve(&red, 3463, &ItemRenderContext::default());
    let green = snapshot.resolve(&green, 3463, &ItemRenderContext::default());
    assert_eq!(red.quads.len(), 24);
    assert_eq!(green.quads.len(), 24);
    assert_eq!(
        red.quads
            .iter()
            .filter(|q| q.tint == Rgba::rgb(0xb0, 0x2e, 0x26))
            .count(),
        6
    );
    assert_eq!(
        green
            .quads
            .iter()
            .filter(|q| q.tint == Rgba::rgb(0x5e, 0x7c, 0x16))
            .count(),
        6
    );
}

#[test]
fn pot_decorations_select_each_saved_face_without_rendering_inventory() {
    let dir = tempfile::tempdir().unwrap();
    special(
        dir.path(),
        "decorated_pot",
        r#"{"type":"minecraft:decorated_pot"}"#,
    );
    for path in [
        "entity/decorated_pot/decorated_pot_base",
        "entity/decorated_pot/decorated_pot_side",
        "entity/decorated_pot/angler_pottery_pattern",
        "entity/decorated_pot/archer_pottery_pattern",
    ] {
        texture(dir.path(), path);
    }
    let mut components = NbtCompound::default();
    components.insert(
        "minecraft:pot_decorations".into(),
        NbtValue::List(NbtList::new(
            NbtTagType::String,
            [
                "minecraft:angler_pottery_sherd",
                "minecraft:brick",
                "minecraft:archer_pottery_sherd",
                "minecraft:brick",
            ]
            .into_iter()
            .map(|v| NbtValue::String(v.into()))
            .collect(),
        )),
    );
    let item = stack("decorated_pot", components);
    let mut renderer = renderer(dir.path());
    renderer.prepare(&item, 4189);
    let snapshot = renderer.snapshot();
    let mesh = snapshot.resolve(&item, 4189, &ItemRenderContext::default());
    // Neck cuboids12 + top/bottom planes4 + four NORTH-only side polygons.
    assert_eq!(mesh.quads.len(), 20);
    let sides: Vec<_> = mesh.quads[16..].iter().map(|q| q.texture).collect();
    assert_ne!(sides[0], sides[1]);
    assert_ne!(sides[0], sides[2]);
    assert_eq!(sides[1], sides[3]);
    assert!(
        mesh.quads[16..]
            .iter()
            .all(|q| q.uv.iter().flatten().all(|v| (0.0..=1.0).contains(v)))
    );
}

#[test]
fn player_profile_local_texture_and_offline_name_choose_distinct_real_skull_atlases() {
    let dir = tempfile::tempdir().unwrap();
    special(
        dir.path(),
        "player_head",
        r#"{"type":"minecraft:player_head"}"#,
    );
    texture(dir.path(), "entity/player/slim/makena");
    texture(dir.path(), "entity/custom_skin");
    let mut named = NbtCompound::default();
    named.insert("minecraft:profile".into(), NbtValue::String("Notch".into()));
    let named = stack("player_head", named);
    let mut profile = NbtCompound::default();
    profile.insert(
        "texture".into(),
        NbtValue::String("minecraft:entity/custom_skin".into()),
    );
    let mut local = NbtCompound::default();
    local.insert("minecraft:profile".into(), NbtValue::Compound(profile));
    let local = stack("player_head", local);
    let mut renderer = renderer(dir.path());
    renderer.prepare(&named, 4435);
    renderer.prepare(&local, 4435);
    let snapshot = renderer.snapshot();
    let named = snapshot.resolve(&named, 4435, &ItemRenderContext::default());
    let local = snapshot.resolve(&local, 4435, &ItemRenderContext::default());
    assert_eq!(named.quads.len(), 12);
    assert_eq!(local.quads.len(), 12);
    assert_ne!(named.quads[0].texture, local.quads[0].texture);
    assert!(
        named
            .quads
            .iter()
            .chain(&local.quads)
            .all(|q| q.texture != NO_TEXTURE)
    );
    assert_eq!(named.bounds, local.bounds);
}

#[test]
fn bundle_saved_contents_are_not_an_invented_selected_item() {
    let dir = tempfile::tempdir().unwrap();
    text(
        dir.path(),
        "assets/minecraft/items/bundle.json",
        r#"{"model":{"type":"minecraft:bundle/selected_item"}}"#,
    );
    let mut components = NbtCompound::default();
    let mut hidden = NbtCompound::default();
    hidden.insert("id".into(), NbtValue::String("minecraft:diamond".into()));
    components.insert(
        "minecraft:bundle_contents".into(),
        NbtValue::List(NbtList::new(
            NbtTagType::Compound,
            vec![NbtValue::Compound(hidden)],
        )),
    );
    let item = stack("bundle", components);
    let mut renderer = renderer(dir.path());
    renderer.prepare(&item, 4189);
    let snapshot = renderer.snapshot();
    let empty = snapshot.resolve(&item, 4189, &ItemRenderContext::default());
    assert!(empty.is_empty());
    let selected = snapshot.resolve(
        &item,
        4189,
        &ItemRenderContext {
            bundle_selected: true,
            ..ItemRenderContext::default()
        },
    );
    assert!(selected.quads.is_empty());
    assert!(selected.has_unresolved_special());
    assert_eq!(selected.diagnostics.missing_special_handlers, 1);
    assert!(
        selected
            .diagnostics
            .special_model_issues
            .iter()
            .any(|issue| issue.contains("transient"))
    );
}

#[test]
fn bundle_selection_is_diagnosed_only_when_its_gui_branch_resolves() {
    let dir = tempfile::tempdir().unwrap();
    text(
        dir.path(),
        "assets/minecraft/items/bundle.json",
        r#"{"model":{
            "type":"minecraft:select",
            "property":"minecraft:display_context",
            "cases":[{"when":"gui","model":{
                "type":"minecraft:condition",
                "property":"minecraft:bundle/has_selected_item",
                "on_true":{"type":"minecraft:bundle/selected_item"},
                "on_false":{"type":"minecraft:model","model":"minecraft:item/bundle"}
            }}],
            "fallback":{"type":"minecraft:model","model":"minecraft:item/bundle"}
        }}"#,
    );
    text(
        dir.path(),
        "assets/minecraft/models/item/bundle.json",
        r#"{"parent":"builtin/generated","textures":{"layer0":"item/bundle"}}"#,
    );
    texture(dir.path(), "item/bundle");
    let bundle = stack("bundle", NbtCompound::default());
    let air = stack("air", NbtCompound::default());
    let mut renderer = renderer(dir.path());
    renderer.prepare(&bundle, 4189);
    renderer.prepare(&air, 4189);
    let snapshot = renderer.snapshot();
    let fixed = ItemRenderContext::default();
    let gui = ItemRenderContext {
        display_context: ItemDisplayContext::Gui,
        ..fixed.clone()
    };
    let selected = snapshot.resolve(
        &bundle,
        4189,
        &ItemRenderContext {
            bundle_selected: true,
            ..gui.clone()
        },
    );
    assert_eq!(
        selected
            .special
            .as_ref()
            .map(|special| special.kind.as_str()),
        Some("bundle/selected_item")
    );
    assert!(selected.quads.is_empty());
    assert_eq!(selected.diagnostics.missing_special_handlers, 1);
    assert_eq!(selected.diagnostics.special_model_issues.len(), 1);
    assert!(selected.diagnostics.special_model_issues[0].contains("transient"));

    assert!(snapshot.diagnostics().special_model_issues.is_empty());
    for context in [
        ItemRenderContext {
            bundle_selected: true,
            ..fixed.clone()
        },
        fixed,
        gui,
    ] {
        let ordinary = snapshot.resolve(&bundle, 4189, &context);
        assert_eq!(ordinary.kind, ItemMeshKind::Generated);
        assert!(!ordinary.quads.is_empty());
        assert_eq!(ordinary.diagnostics.missing_special_handlers, 0);
        assert!(ordinary.diagnostics.special_model_issues.is_empty());
        let unrelated = snapshot.resolve(&air, 4189, &context);
        assert!(unrelated.is_empty());
        assert!(unrelated.diagnostics.special_model_issues.is_empty());
    }
}

#[test]
fn malformed_empty_texture_assets_and_missing_base_models_remain_diagnosed() {
    let dir = tempfile::tempdir().unwrap();
    special(
        dir.path(),
        "chest",
        r#"{"type":"minecraft:chest","texture":"normal"}"#,
    );
    text(dir.path(), "assets/minecraft/models/item/base.json", "");
    text(
        dir.path(),
        "assets/minecraft/textures/entity/chest/normal.png",
        "",
    );
    let item = stack("chest", NbtCompound::default());
    let mut renderer = renderer(dir.path());
    renderer.prepare(&item, 4189);
    let mesh = renderer
        .snapshot()
        .resolve(&item, 4189, &ItemRenderContext::default());
    assert_eq!(mesh.quads.len(), 18);
    assert!(mesh.diagnostics.missing_models > 0);
    assert!(mesh.diagnostics.missing_textures > 0);
    assert!(mesh.quads.iter().all(|q| q.texture == NO_TEXTURE));
}

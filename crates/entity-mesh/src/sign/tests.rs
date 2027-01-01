use super::*;
use blockscope_scene::{BlockEntity, BlockStateKey, PackedIndices};

#[test]
fn later_lines_require_an_in_bounds_sign_block() {
    let mut data = NbtCompound::default();
    data.insert("Text2".into(), NbtValue::String("saved".into()));
    let region = Region {
        name: "test".into(),
        origin: [4, 5, 6],
        size: [2, 1, 1],
        data_version: 3700,
        palette: vec![
            BlockStateKey::simple("minecraft:chest"),
            BlockStateKey::simple("minecraft:oak_sign"),
        ],
        states: PackedIndices::from_values(2, &[0, 1]).unwrap(),
        block_entities: vec![BlockEntity {
            id: "sign".into(),
            local_pos: [0; 3],
            data,
        }],
        entities: vec![],
        pending_fluid_tick_count: 0,
        pending_block_tick_count: 0,
    };
    let mut scene = Scene::new(Default::default(), vec![region], vec![]).unwrap();
    for (x, expected) in [(0, false), (1, true), (2, false)] {
        scene.regions[0].block_entities[0].local_pos[0] = x;
        assert_eq!(has_sign_text(&scene), expected);
    }
    let block = &mut scene.regions[0].block_entities[0];
    block.local_pos[0] = 1;
    block.id = "minecraft:hanging_sign".into();
    assert!(!has_sign_text(&scene));
    scene.regions[0].block_entities[0].id = "unknown".into();
    assert!(has_sign_text(&scene));
}

fn text_snapshot() -> (tempfile::TempDir, TextSnapshot) {
    let dir = tempfile::tempdir().unwrap();
    let font = dir.path().join("assets/minecraft/font");
    let images = dir.path().join("assets/minecraft/textures/font");
    std::fs::create_dir_all(&font).unwrap();
    std::fs::create_dir_all(&images).unwrap();
    std::fs::write(font.join("default.json"),
        r#"{"providers":[{"type":"bitmap","file":"minecraft:font/witness.png","ascent":7,"height":8,"chars":["A"]}]}"#).unwrap();
    let mut encoder = png::Encoder::new(
        std::fs::File::create(images.join("witness.png")).unwrap(),
        8,
        8,
    );
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(&[255; 8 * 8 * 4]).unwrap();
    writer.finish().unwrap();
    let mut source = blockscope_material::AssetSource::new();
    source.add_dir(dir.path()).unwrap();
    let renderer = TextRenderer::open(source).unwrap();
    (dir, renderer.snapshot())
}

#[test]
fn poplar_sign_variants_render_saved_text_on_both_faces() {
    let (_dir, text) = text_snapshot();
    let messages = NbtValue::List(blockscope_nbt::NbtList::new(
        blockscope_nbt::NbtTagType::String,
        vec![NbtValue::String("A".into())],
    ));
    let mut data = NbtCompound::default();
    for (key, color) in [("front_text", "red"), ("back_text", "blue")] {
        let mut side = NbtCompound::default();
        side.insert("messages".into(), messages.clone());
        side.insert("color".into(), NbtValue::String(color.into()));
        data.insert(key.into(), NbtValue::Compound(side));
    }

    for (name, property, value) in [
        ("minecraft:poplar_sign", "rotation", "0"),
        ("minecraft:poplar_wall_sign", "facing", "south"),
        ("minecraft:poplar_hanging_sign", "rotation", "0"),
        ("minecraft:poplar_wall_hanging_sign", "facing", "south"),
    ] {
        let state = BlockStateKey::new(name, [(property.into(), value.into())].into());
        let quads = SignGeometry::from_state(&state)
            .map(|geometry| sign_quads(geometry, &data, &text, Some(0)).quads)
            .unwrap_or_default();
        let [front, back] = quads.as_slice() else {
            panic!(
                "{name}: expected one glyph on each face, got {}",
                quads.len()
            );
        };
        assert_eq!(front.normal, [0.0, 0.0, 1.0], "{name}");
        assert_eq!(back.normal, [0.0, 0.0, -1.0], "{name}");
        assert_eq!(front.color, [102, 0, 0, 255], "{name}");
        assert_eq!(back.color, [0, 0, 102, 255], "{name}");
        assert!(front.positions[0][2] > back.positions[0][2], "{name}");
    }
}

#[test]
fn hanging_text_has_its_own_scale_spacing_front_and_back_mounts() {
    let (_dir, text) = text_snapshot();
    let mut side = NbtCompound::default();
    side.insert(
        "messages".into(),
        NbtValue::List(blockscope_nbt::NbtList::new(
            blockscope_nbt::NbtTagType::String,
            vec![NbtValue::String("A".into()), NbtValue::String("A".into())],
        )),
    );
    let mut data = NbtCompound::default();
    data.insert("front_text".into(), NbtValue::Compound(side.clone()));
    data.insert("back_text".into(), NbtValue::Compound(side));
    let regular = sign_quads(
        SignGeometry::from_state(&BlockStateKey::simple("minecraft:oak_sign")).unwrap(),
        &data,
        &text,
        Some(0),
    )
    .quads;
    let hanging = sign_quads(
        SignGeometry::from_state(&BlockStateKey::simple("minecraft:oak_hanging_sign")).unwrap(),
        &data,
        &text,
        Some(0),
    )
    .quads;
    assert_eq!(hanging.len(), 4);
    let width = |q: &EntityQuad| {
        q.positions
            .iter()
            .map(|p| p[0])
            .fold(f64::NEG_INFINITY, f64::max)
            - q.positions
                .iter()
                .map(|p| p[0])
                .fold(f64::INFINITY, f64::min)
    };
    assert!((width(&hanging[0]) / width(&regular[0]) - 1.35).abs() < 1e-5);
    assert!(
        (hanging[0].positions[0][1] - hanging[1].positions[0][1] - 9.0 * 0.225 / 16.0).abs() < 1e-6
    );
    assert!((hanging[0].positions[0][2] - 0.573).abs() < 1e-6);
    assert!((hanging[2].positions[0][2] - 0.427).abs() < 1e-6);
    assert_eq!(hanging[0].normal, [0.0, 0.0, 1.0]);
    assert_eq!(hanging[2].normal, [0.0, 0.0, -1.0]);
}

#[test]
fn hanging_text_clips_at_sixty_pixels_instead_of_regular_ninety() {
    let (_dir, text) = text_snapshot();
    let mut data = NbtCompound::default();
    data.insert("Text1".into(), NbtValue::String("AAAAAAAAAAAAAAA".into()));
    let regular = sign_quads(
        SignGeometry::from_state(&BlockStateKey::simple("minecraft:oak_sign")).unwrap(),
        &data,
        &text,
        Some(0),
    )
    .quads;
    let hanging = sign_quads(
        SignGeometry::from_state(&BlockStateKey::simple("minecraft:oak_hanging_sign")).unwrap(),
        &data,
        &text,
        Some(0),
    )
    .quads;
    assert!(regular.len() > hanging.len());
    let min = hanging
        .iter()
        .flat_map(|q| q.positions)
        .map(|p| p[0])
        .fold(f64::INFINITY, f64::min);
    let max = hanging
        .iter()
        .flat_map(|q| q.positions)
        .map(|p| p[0])
        .fold(f64::NEG_INFINITY, f64::max);
    assert!(max - min <= 60.0 * 0.225 / 16.0);
}

#[test]
fn glowing_sign_placement_matches_affine_translation_bit_for_bit() {
    let (_dir, text) = text_snapshot();
    let raw = r#"{"text":"A","italic":true}"#;
    let mut side = NbtCompound::default();
    side.insert("has_glowing_text".into(), NbtValue::Int(1));
    side.insert(
        "messages".into(),
        NbtValue::List(blockscope_nbt::NbtList::new(
            blockscope_nbt::NbtTagType::String,
            vec![NbtValue::String(raw.into()); 4],
        )),
    );
    let mut data = NbtCompound::default();
    data.insert("front_text".into(), NbtValue::Compound(side.clone()));
    data.insert("back_text".into(), NbtValue::Compound(side));
    let layout = text.layout_first_line(&TextComponent::from_json(raw), &TextOptions::default());
    let glyph = &layout.quads[0];
    let world = [-1_234_567.0, 0.0, 999.0];
    let mut cache = SignText::default();
    for (name, property, value) in [
        ("oak_sign", "rotation", "0"),
        ("oak_sign", "rotation", "13"),
        ("oak_wall_sign", "facing", "east"),
        ("oak_hanging_sign", "rotation", "3"),
        ("oak_wall_hanging_sign", "facing", "west"),
    ] {
        let state = BlockStateKey::new(name, [(property.into(), value.into())].into());
        let geometry = SignGeometry::from_state(&state).unwrap();
        let mut actual = Vec::new();
        cache
            .try_sign_quads(geometry, &data, &text, Some(7), world, |quad, extends| {
                if !extends {
                    let glyph: &[EntityQuad] = &actual[actual.len() / 9 * 9..];
                    for p in quad.positions {
                        for axis in 0..3 {
                            assert!(
                                glyph
                                    .iter()
                                    .flat_map(|q| q.positions)
                                    .any(|v| v[axis] == p[axis])
                            );
                        }
                    }
                }
                actual.push(quad);
                Ok::<_, ()>(())
            })
            .unwrap();
        assert_eq!(actual.len(), 2 * 4 * 9);
        for (i, quad) in actual.iter().enumerate() {
            let back = i >= 36;
            let row = (i / 9 % 4) as f32;
            let (dx, dy) = [
                (-1., -1.),
                (-1., 0.),
                (-1., 1.),
                (0., -1.),
                (0., 1.),
                (1., -1.),
                (1., 0.),
                (1., 1.),
                (0., 0.),
            ][i % 9];
            let depth = if i % 9 == 8 { 0.0 } else { -0.002 };
            let mut reference = quad.clone();
            reference.normal = geometry
                .model_normal([0.0, 0.0, if back { 1. } else { -1. }])
                .map(f64::from);
            reference.positions = [3, 2, 1, 0].map(|v| {
                let [x, y] = glyph.vertices[v];
                let x = x - layout.lines[0].width / 2.0 + dx;
                let [x, y, z] = if geometry.hanging {
                    [
                        x * 0.225,
                        -5.12 - (y + row * 9.0 - 18.0 + dy) * 0.225,
                        1.168 + depth,
                    ]
                } else {
                    [
                        x / 6.0,
                        16.0 / 3.0 - (y + row * 10.0 - 20.0 + dy) / 6.0,
                        16.0 * 0.046666667 + depth,
                    ]
                };
                geometry
                    .transform_point(if back { [-x, y, -z] } else { [x, y, z] })
                    .map(|v| f64::from(v) / 16.0)
            });
            reference.transform(crate::Transform::translation(world));
            assert_eq!(
                quad.normal.map(f64::to_bits),
                reference.normal.map(f64::to_bits)
            );
            assert_eq!(
                quad.positions.map(|p| p.map(f64::to_bits)),
                reference.positions.map(|p| p.map(f64::to_bits))
            );
            assert_eq!(quad.texture, glyph.texture + 7);
        }
    }
}

#[test]
fn repeated_sign_lines_keep_visibility_tint_and_missing_glyphs_separate() {
    let (_dir, text) = text_snapshot();
    let mut cache = SignText::default();
    let geometry = SignGeometry::from_state(&BlockStateKey::simple("oak_sign")).unwrap();
    let mut data = NbtCompound::default();
    data.insert("Text1".into(), NbtValue::String("AB".into()));
    let mut blue = data.clone();
    blue.insert("Color".into(), NbtValue::String("blue".into()));
    for (data, offset, expected) in [
        (&data, None, [0, 0, 0, 255]),
        (&data, Some(0), [0, 0, 0, 255]),
        (&blue, Some(5), [0, 0, 102, 255]),
        (&data, Some(3), [0, 0, 0, 255]),
    ] {
        let mut quads = Vec::new();
        let missing = cache
            .try_sign_quads(geometry, data, &text, offset, [0.0; 3], |q, _| {
                quads.push(q);
                Ok::<_, ()>(())
            })
            .unwrap();
        assert!(missing);
        if let Some(offset) = offset {
            assert_eq!(quads.len(), 2);
            assert_eq!(quads[0].color, expected);
            assert_eq!(
                quads[0].texture,
                text.layout(&TextComponent::literal("A"), &TextOptions::default())
                    .quads[0]
                    .texture
                    + offset
            );
        } else {
            assert!(quads.is_empty());
        }
    }
    let failure = cache.try_sign_quads(geometry, &data, &text, Some(0), [0.0; 3], |_, _| {
        Err("limit")
    });
    assert_eq!(failure, Err("limit"));
}

#[test]
fn unavailable_sign_glyph_is_reported_without_hiding_other_text() {
    let (_dir, text) = text_snapshot();
    let mut data = NbtCompound::default();
    data.insert("Text1".into(), NbtValue::String("AB".into()));
    let output = sign_quads(
        SignGeometry::from_state(&BlockStateKey::simple("minecraft:oak_hanging_sign")).unwrap(),
        &data,
        &text,
        Some(0),
    );
    assert!(output.missing_resources);
    assert!(!output.quads.is_empty());
}

#[test]
fn missing_sign_fonts_report_saved_line_paths_without_changing_fallback() {
    use crate::diagnostics::MISSING_TEXT;
    use crate::{EntityContentOptions, ScenePreparationOptions, prepare_scene_mesh};
    use blockscope_material::{AssetSource, MaterialSet};
    use blockscope_mesh::MeshLimits;

    let (dir, _) = text_snapshot();
    let fonts = dir.path().join("assets/minecraft/font");
    std::fs::copy(fonts.join("default.json"), fonts.join("custom.json")).unwrap();
    let mut source = AssetSource::new();
    source.add_dir(dir.path()).unwrap();
    let materials = MaterialSet::open(source).unwrap();

    let missing = r#"{"text":"","font":"private-font-name","extra":[{"text":"A"}]}"#;
    let valid = r#"{"text":"A","font":"custom"}"#;
    let empty = r#"{"text":"","font":"another-missing"}"#;
    let record = |x, lines: &[(&str, &str)]| {
        let mut data = NbtCompound::default();
        for (field, line) in lines {
            data.insert((*field).into(), NbtValue::String((*line).into()));
        }
        BlockEntity {
            id: "minecraft:sign".into(),
            local_pos: [x, 0, 0],
            data,
        }
    };
    let mut modern = record(2, &[]);
    for (key, line) in [("front_text", valid), ("back_text", missing)] {
        let mut side = NbtCompound::default();
        side.insert(
            "messages".into(),
            NbtValue::List(blockscope_nbt::NbtList::new(
                blockscope_nbt::NbtTagType::String,
                vec![
                    NbtValue::String(empty.into()),
                    NbtValue::String(line.into()),
                ],
            )),
        );
        modern.data.insert(key.into(), NbtValue::Compound(side));
    }
    let region = Region {
        name: "test signs".into(),
        origin: [4, 5, 6],
        size: [4, 1, 1],
        data_version: 3700,
        palette: vec![BlockStateKey::simple("minecraft:oak_sign")],
        states: PackedIndices::from_values(1, &[0; 4]).unwrap(),
        block_entities: vec![
            record(0, &[]),
            record(1, &[("Text1", empty), ("Text2", missing)]),
            modern,
            record(3, &[("Text1", valid)]),
        ],
        entities: vec![],
        pending_fluid_tick_count: 0,
        pending_block_tick_count: 0,
    };
    let scene = Scene::new(Default::default(), vec![region], vec![]).unwrap();
    let prepare = |include_block_entity_details| {
        prepare_scene_mesh(
            &scene,
            Some(&materials),
            &MeshLimits::default(),
            ScenePreparationOptions {
                content: EntityContentOptions {
                    include_entities: false,
                    include_block_entity_details,
                },
                threads: 1,
                ..Default::default()
            },
            None,
        )
        .unwrap()
    };
    let detailed = prepare(true);
    let base = prepare(false);
    assert_eq!(
        detailed.mesh.statistics.quads - base.mesh.statistics.quads,
        4
    );
    assert!(
        base.report
            .diagnostics
            .iter()
            .all(|diagnostic| diagnostic.code != MISSING_TEXT)
    );
    assert!(scene.diagnostics.is_empty());

    let missing_diagnostics: Vec<_> = detailed
        .report
        .diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.code == MISSING_TEXT)
        .map(|diagnostic| {
            (
                diagnostic.region.as_str(),
                diagnostic.entity_id.as_str(),
                diagnostic.entity_index,
                diagnostic.message.as_str(),
            )
        })
        .collect();
    assert_eq!(
        missing_diagnostics,
        [
            (
                "test signs",
                "minecraft:sign",
                1,
                "block [1, 0, 0]: sign font unavailable at Text2"
            ),
            (
                "test signs",
                "minecraft:sign",
                2,
                "block [2, 0, 0]: sign font unavailable at back_text.messages[1]",
            ),
        ],
    );
}

fn overlapping_sign_region(name: &str, block: &str, line: Option<&str>) -> Region {
    Region {
        name: name.into(),
        origin: [-17, -2, -1],
        size: [1; 3],
        data_version: 5023,
        palette: vec![BlockStateKey::simple(block)],
        states: PackedIndices::from_values(1, &[0]).unwrap(),
        block_entities: line
            .map(|line| {
                let mut data = NbtCompound::default();
                data.insert("Text1".into(), NbtValue::String(line.into()));
                BlockEntity {
                    id: "minecraft:sign".into(),
                    local_pos: [0; 3],
                    data,
                }
            })
            .into_iter()
            .collect(),
        entities: vec![],
        pending_fluid_tick_count: 0,
        pending_block_tick_count: 0,
    }
}

#[test]
fn cached_font_audit_distinguishes_literal_compounds_and_reports_each_saved_path() {
    let (_dir, text) = text_snapshot();
    let raw = r#"{"text":"A","font":"absent"}"#;
    let mut region = overlapping_sign_region("mixed", "minecraft:oak_sign", Some(raw));
    let record = &mut region.block_entities[0];
    record
        .data
        .insert("Text3".into(), NbtValue::String(raw.into()));
    let mut literal = NbtCompound::default();
    literal.insert("text".into(), NbtValue::String(raw.into()));
    let mut side = NbtCompound::default();
    side.insert(
        "messages".into(),
        NbtValue::List(blockscope_nbt::NbtList::new(
            blockscope_nbt::NbtTagType::Compound,
            vec![NbtValue::Compound(literal)],
        )),
    );
    record
        .data
        .insert("back_text".into(), NbtValue::Compound(side));
    let scene = Scene::new(Default::default(), vec![region], vec![]).unwrap();
    let diagnostics = missing_sign_font_diagnostics(&scene, &text);
    assert_eq!(diagnostics.len(), 1);
    assert_eq!(
        diagnostics[0].message,
        "block [0, 0, 0]: sign font unavailable at Text1, Text3"
    );
}

#[test]
fn overwritten_signs_keep_diagnostics_without_growing_bounds_or_using_geometry_budget() {
    use crate::{EntityContentOptions, EntityMeshLimits, prepare_entity_mesh};
    use blockscope_material::{AssetSource, MaterialSet};

    let (dir, _) = text_snapshot();
    let mut source = AssetSource::new();
    source.add_dir(dir.path()).unwrap();
    let materials = MaterialSet::open(source).unwrap();
    let limits = EntityMeshLimits {
        max_quads: 0,
        max_vertices: 0,
        max_pages: 0,
        ..Default::default()
    };
    for (sign, cover) in [
        ("minecraft:oak_sign", "minecraft:air"),
        ("minecraft:poplar_sign", "minecraft:stone"),
    ] {
        let scene = Scene::new(
            Default::default(),
            vec![
                overlapping_sign_region("old", sign, Some(r#"{"text":"A","font":"absent"}"#)),
                overlapping_sign_region("new", cover, None),
            ],
            vec![],
        )
        .unwrap();
        let prepared = prepare_entity_mesh(
            &scene,
            Some(&materials),
            None,
            &limits,
            EntityContentOptions::default(),
            u64::MAX,
        )
        .unwrap_or_else(|error| panic!("{sign} covered by {cover}: {error}"));
        assert_eq!(prepared.mesh.bounds, scene.bounds);
        assert_eq!(prepared.mesh.statistics.quads, 0);
        assert!(prepared.mesh.pages.is_empty());
        assert!(prepared.mesh.diagnostics.iter().any(|diagnostic| {
            diagnostic.region == "old"
                && diagnostic.code == MISSING_TEXT
                && diagnostic.message.ends_with("at Text1")
        }));
    }
}

#[test]
fn parallel_sign_stream_keeps_hidden_audit_and_splits_glowing_rows_in_order() {
    use crate::{ScenePreparationOptions, prepare_scene_stream};
    use blockscope_material::{AssetSource, MaterialSet};
    use std::ops::ControlFlow;

    let (dir, _) = text_snapshot();
    let mut source = AssetSource::new();
    source.add_dir(dir.path()).unwrap();
    let materials = MaterialSet::open(source).unwrap();
    let old = overlapping_sign_region(
        "old",
        "minecraft:oak_sign",
        Some(r#"{"text":"A","font":"absent"}"#),
    );
    let mut visible = overlapping_sign_region("new", "minecraft:oak_sign", Some("AAAA"));
    let mut sign = visible.block_entities.pop().unwrap();
    sign.data.insert("GlowingText".into(), NbtValue::Byte(1));
    visible.block_entities = vec![sign; 513];
    let scene = Scene::new(Default::default(), vec![old, visible], vec![]).unwrap();
    let prepare = |threads| {
        prepare_scene_stream(
            &scene,
            Some(&materials),
            &Default::default(),
            ScenePreparationOptions {
                threads,
                ..Default::default()
            },
        )
        .unwrap()
    };
    let serial = prepare(1);
    let parallel = prepare(4);
    assert_eq!(parallel.report.entities.quads, 513 * 4 * 9);
    assert_eq!(parallel.report.entities, serial.report.entities);
    assert_eq!(parallel.render_bounds, serial.render_bounds);
    assert_eq!(parallel.report.diagnostics, serial.report.diagnostics);
    assert!(
        parallel
            .report
            .diagnostics
            .iter()
            .any(|d| d.region == "old")
    );
    let mut batches = Vec::new();
    let flow = serial
        .try_stream_supplement(|batch| {
            batches.push(batch);
            ControlFlow::<()>::Continue(())
        })
        .unwrap();
    assert!(flow.is_continue());
    let mut batches = batches.into_iter();
    let flow = parallel
        .try_stream_supplement(|batch| {
            assert_eq!(batch, batches.next().unwrap());
            ControlFlow::<()>::Continue(())
        })
        .unwrap();
    assert!(flow.is_continue());
    assert!(batches.next().is_none());
}

#[test]
fn later_sign_uses_only_its_own_text_at_an_overlapping_cell() {
    use crate::{EntityContentOptions, EntityMeshLimits, prepare_entity_mesh};
    use blockscope_material::{AssetSource, MaterialSet};

    let (dir, _) = text_snapshot();
    std::fs::write(
        dir.path().join("assets/minecraft/font/unsupported.json"),
        r#"{"providers":[{"type":"unsupported"}]}"#,
    )
    .unwrap();
    let mut source = AssetSource::new();
    source.add_dir(dir.path()).unwrap();
    let materials = MaterialSet::open(source).unwrap();
    let old = overlapping_sign_region(
        "old",
        "minecraft:oak_sign",
        Some(r#"{"text":"AA","color":"red","font":"unsupported"}"#),
    );
    let new = overlapping_sign_region(
        "new",
        "minecraft:oak_sign",
        Some(r#"{"text":"A","color":"blue"}"#),
    );
    let prepare = |regions, max_quads| {
        let scene = Scene::new(Default::default(), regions, vec![]).unwrap();
        prepare_entity_mesh(
            &scene,
            Some(&materials),
            None,
            &EntityMeshLimits {
                max_quads,
                ..Default::default()
            },
            EntityContentOptions::default(),
            u64::MAX,
        )
    };
    let control = prepare(vec![new.clone()], 1).unwrap().mesh;
    let audit = prepare(vec![old.clone(), new.clone()], 3).unwrap();
    assert_eq!(audit.resources.text.unsupported_providers, 1);
    assert!(audit.mesh.diagnostics.iter().any(|d| d.region == "old"));
    assert!(
        audit.mesh.diagnostics.iter().all(|d| d.region != "new"),
        "{:?}",
        audit.mesh.diagnostics
    );
    let overlap = prepare(vec![old.clone(), new.clone()], 1).unwrap().mesh;
    assert_eq!(overlap.statistics.quads, 1);
    assert_eq!(overlap.bounds, control.bounds);
    assert_eq!(overlap.pages[0].quads, control.pages[0].quads);
    assert_eq!(
        prepare(vec![old, new], 0).err().unwrap().code,
        "ENTITY_MESH_LIMIT"
    );
}

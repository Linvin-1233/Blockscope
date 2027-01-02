use crate::{RenderOptions, RenderPrecision, StreamingRenderer, nbt, support};
use blockscope_material::TextureSet;
use blockscope_mesh::{BlockCatalog, ColorBlockCatalog, MeshLimits, ResolvedBlock, build_mesh};
use blockscope_scene::BlockStateKey;
use std::sync::Arc;

struct Mixed(ColorBlockCatalog);

#[test]
fn prepared_limits_and_winning_non_air_inventory() {
    let scene = support::scene(vec![
        support::region("base", [0; 3], [4, 1, 1], &["test:missing"], &[0; 4]),
        support::region("cover", [1, 0, 0], [3, 1, 1], &["minecraft:stone"], &[0; 3]),
        support::region("erase", [2, 0, 0], [2, 1, 1], &["minecraft:air"], &[0; 2]),
    ]);
    let options = RenderOptions {
        width: 65,
        height: 65,
        ..Default::default()
    };
    for (max_quads, max_vertices) in [(1, 100), (100, 4), (100, 400)] {
        let limits = MeshLimits {
            max_quads,
            max_vertices,
            ..Default::default()
        };
        let prepared =
            blockscope_entity_mesh::prepare_scene_stream(&scene, None, &limits, Default::default())
                .unwrap();
        let result = StreamingRenderer::pull_prepared(&options, &prepared, None);
        if max_quads == 1 || max_vertices == 4 {
            assert_eq!(
                result.unwrap_err().code,
                crate::RenderErrorCode::MeshLimitExceeded
            );
        } else {
            let (_, s) = result.unwrap();
            assert_eq!(
                (s.blocks_visited, s.blocks_rendered, s.unknown_blocks),
                (2, 2, 1)
            );
        }
    }
}

impl BlockCatalog for Mixed {
    fn resolve(&self, state: &BlockStateKey) -> ResolvedBlock {
        let mut block = self.0.resolve(state);
        if state.name == "test:cross" {
            block.layer = blockscope_mesh::RenderLayer::Translucent;
            let model = Arc::make_mut(&mut block.model);
            model.is_full_cube = false;
            model.quads.retain(|q| q.normal[2] > 0.);
            model.quads = vec![model.quads[0].clone(); 3];
            for (i, q) in model.quads.iter_mut().enumerate() {
                q.cullface = None;
                q.texture = i as u16;
                q.shade = false;
                for [x, _, z] in &mut q.vertices {
                    *z = match i {
                        0 => 8.,
                        1 => 16. - *x,
                        _ => {
                            *x = *x * 2. - 8.;
                            0.
                        }
                    };
                }
            }
        }
        if state.name.starts_with("test:veil") {
            block.layer = blockscope_mesh::RenderLayer::Translucent;
            for q in &mut Arc::make_mut(&mut block.model).quads {
                q.texture = 0;
                q.tint = blockscope_mesh::Rgba::new(255, 0, 0, 1);
            }
        }
        if matches!(state.name.as_str(), "test:blue" | "test:red") {
            block.layer = blockscope_mesh::RenderLayer::Translucent;
            block.color = if state.name == "test:blue" {
                blockscope_mesh::Rgba::new(0, 0, 255, 1)
            } else {
                blockscope_mesh::Rgba::new(255, 0, 0, 1)
            };
        }
        if state.name == "test:reach" {
            block.layer = blockscope_mesh::RenderLayer::Translucent;
            block.color = blockscope_mesh::Rgba::new(255, 0, 0, 88);
            let model = Arc::make_mut(&mut block.model);
            model.is_full_cube = false;
            for q in &mut model.quads {
                for v in &mut q.vertices {
                    v[0] += 20.;
                }
            }
        }
        if state.name == "test:far" {
            let model = Arc::make_mut(&mut block.model);
            model.is_full_cube = false;
            for q in &mut model.quads {
                for v in &mut q.vertices {
                    v[0] += 1024.;
                }
            }
        }
        if state.name == "test:overhang" {
            let model = Arc::make_mut(&mut block.model);
            model.is_full_cube = false;
            for q in &mut model.quads {
                q.cullface = None;
                for v in &mut q.vertices {
                    v[0] += 9.;
                }
            }
        }
        block
    }
}

#[test]
fn transparent_sheet_does_not_reorder_crossing_glass() {
    let scene = support::scene(vec![support::region(
        "cross",
        [0; 3],
        [1; 3],
        &["test:cross"],
        &[0],
    )]);
    let mut textures = TextureSet::new();
    for color in [[255, 0, 0, 128], [0, 0, 255, 128], [0, 255, 0, 0]] {
        textures.insert_rgba(1, 1, color.to_vec()).unwrap();
    }
    let options = RenderOptions {
        width: 99,
        height: 71,
        yaw: 0.,
        elevation: 0.,
        supersample: 1,
        ..Default::default()
    };
    let catalog = Mixed(ColorBlockCatalog::default());
    let mesh = build_mesh(&scene, &catalog, &MeshLimits::default()).unwrap();
    let mut old = StreamingRenderer::new(&scene, &options, Some(&textures)).unwrap();
    old.render_pages(&mesh.pages).unwrap();
    let expected = old.finish().unwrap();
    let (actual, _) = StreamingRenderer::pull(&scene, &options, &catalog, &textures, None).unwrap();
    for (i, (a, b)) in actual
        .rgba
        .chunks(4)
        .zip(expected.rgba.chunks(4))
        .enumerate()
    {
        assert_eq!(a, b, "pixel {i}");
    }
}

#[test]
fn center_billboard_keeps_a_subpixel_front_without_widening_it_with_side_faces() {
    use nbt::*;
    let (_dir, materials) = glass_pack(128);
    let mut data = string("id", "minecraft:block_display");
    data.extend(string("billboard", "center"));
    data.extend(double_list("Pos", &[1.995, 1.995, 1.]));
    data.extend(compound(
        "block_state",
        &string("Name", "minecraft:red_stained_glass"),
    ));
    data.extend(compound(
        "transformation",
        &float_list("scale", &[0.01, 0.01, 1.]),
    ));
    let region = region_with_palette_and_lists(
        "r",
        [0; 3],
        [4; 3],
        None,
        &[palette_entry("minecraft:air")],
        &[0; 2],
        &RegionLists {
            entities: vec![compound_payload(&data)],
            ..Default::default()
        },
    );
    let bytes = litematic(7, None, 3465, &[], &[region]);
    let scene = blockscope_core::LitematicFile::parse_for_render(
        &bytes,
        &Default::default(),
        &Default::default(),
    )
    .unwrap()
    .into_scene()
    .unwrap();
    let prepared = blockscope_entity_mesh::prepare_scene_stream(
        &scene,
        Some(&materials),
        &MeshLimits::default(),
        Default::default(),
    )
    .unwrap();
    let options = RenderOptions {
        width: 65,
        height: 65,
        padding: 0.,
        yaw: 0.,
        elevation: 0.,
        supersample: 1,
        ..Default::default()
    };
    let (image, _) = StreamingRenderer::pull_prepared(&options, &prepared, None).unwrap();
    // The 0.1625-pixel square covers just the center sample. Its depth is invisible.
    for (i, pixel) in image.rgba.as_chunks::<4>().0.iter().enumerate() {
        let (x, y) = (i % 65, i / 65);
        assert_eq!(pixel[3] != 0, (x, y) == (32, 32), "{x},{y}");
    }
}

#[test]
fn foreground_sheet_survives_display_instancing() {
    use nbt::*;
    let display = |name, pos: [f64; 3], scale| {
        let mut data = string("id", "minecraft:block_display");
        data.extend(double_list("Pos", &pos));
        data.extend(compound("block_state", &string("Name", name)));
        if scale != 1. {
            data.extend(compound(
                "transformation",
                &float_list("scale", &[scale; 3]),
            ));
        }
        compound_payload(&data)
    };
    let red = "minecraft:red_stained_glass";
    let blue = "minecraft:blue_stained_glass";
    let (_dir, materials) = glass_pack(128);
    let mut entities: Vec<_> = (0..24)
        .map(|i| display(red, [0., 0., 16. + i as f64 * 0.5], 1.))
        .collect();
    entities.push(display(blue, [0., 0., 30.], 2.));
    let mut seed = 0x1234abcd_u32;
    let mut words = [0i64; 4];
    for z in 0..16 {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        words[0] |= (1 + i64::from(seed >> 31)) << (4 * z);
    }
    for count in [1023, 1024] {
        entities.resize(count, display("minecraft:stone", [1., 1., 0.], 1.));
        let region = region_with_palette_and_lists(
            "r",
            [0; 3],
            [2, 2, 32],
            None,
            &["minecraft:air", red, blue].map(palette_entry),
            &words,
            &RegionLists {
                entities: entities.clone(),
                ..Default::default()
            },
        );
        let bytes = litematic(7, None, 3465, &[], &[region]);
        let scene = blockscope_core::LitematicFile::parse_for_render(
            &bytes,
            &Default::default(),
            &Default::default(),
        )
        .unwrap()
        .into_scene()
        .unwrap();
        assert_eq!(
            scene.entity_instances.iter().flatten().count(),
            if count == 1024 { count } else { 0 }
        );
        let prepared = blockscope_entity_mesh::prepare_scene_stream(
            &scene,
            Some(&materials),
            &MeshLimits::default(),
            Default::default(),
        )
        .unwrap();
        let options = RenderOptions {
            width: 321,
            height: 321,
            yaw: 0.,
            elevation: 0.,
            supersample: 1,
            ..Default::default()
        };
        let mut old = StreamingRenderer::new(&scene, &options, Some(&prepared.textures)).unwrap();
        let _ = prepared
            .try_stream_pages(None, |pages| {
                old.render_pages(&pages).unwrap();
                std::ops::ControlFlow::<()>::Continue(())
            })
            .unwrap();
        let expected = old.finish().unwrap();
        let (actual, _) = StreamingRenderer::pull_prepared(&options, &prepared, None).unwrap();
        for (i, (a, b)) in actual
            .rgba
            .chunks(4)
            .zip(expected.rgba.chunks(4))
            .enumerate()
        {
            assert_eq!(a, b, "count {count}, pixel {i}");
        }
    }
}

#[test]
fn deep_low_alpha_ray_keeps_far_layers_in_blend_order() {
    let scene = support::scene(vec![support::region(
        "glass",
        [0; 3],
        [1, 1, 8301],
        &["test:blue", "test:red"],
        &(0..8301).map(|i| i % 2).collect::<Vec<_>>(),
    )]);
    let catalog = Mixed(ColorBlockCatalog::default());
    let textures = TextureSet::new();
    let options = RenderOptions {
        width: 1,
        height: 1,
        padding: 0.,
        yaw: 0.,
        elevation: 0.,
        threads: 1,
        supersample: 1,
        ..Default::default()
    };
    let mesh = build_mesh(&scene, &catalog, &MeshLimits::default()).unwrap();
    let mut old = StreamingRenderer::new(&scene, &options, Some(&textures)).unwrap();
    old.render_pages(&mesh.pages).unwrap();
    let (actual, _) = StreamingRenderer::pull(&scene, &options, &catalog, &textures, None).unwrap();
    assert_eq!(actual.rgba, old.finish().unwrap().rgba);

    // Two normalized alpha bytes multiply to 1/65025. An opaque far
    // block still contributes through every layer of this stack.
    let mut textures = TextureSet::new();
    textures.insert_rgba(1, 1, vec![255, 255, 255, 1]).unwrap();
    let mut values: Vec<_> = (0..8301).map(|i| i % 2).collect();
    values[0] = 2;
    let scene = support::scene(vec![support::region(
        "veil",
        [0; 3],
        [1, 1, 8301],
        &["test:veil_a", "test:veil_b", "minecraft:stone"],
        &values,
    )]);
    let mesh = build_mesh(&scene, &catalog, &MeshLimits::default()).unwrap();
    let mut old = StreamingRenderer::new(&scene, &options, Some(&textures)).unwrap();
    old.render_pages(&mesh.pages).unwrap();
    let expected = old.finish().unwrap();
    let (actual, _) = StreamingRenderer::pull(&scene, &options, &catalog, &textures, None).unwrap();
    assert_eq!(actual.rgba, expected.rgba);
}

#[test]
fn mixed_blocks_match_page_order_and_fluid_surfaces() {
    let catalog = Mixed(ColorBlockCatalog::default());
    let textures = TextureSet::new();
    let mut palette = [
        "minecraft:air",
        "minecraft:stone",
        "minecraft:glass",
        "minecraft:water",
        "minecraft:lava",
        "minecraft:oak_leaves",
        "minecraft:end_gateway",
        "minecraft:end_portal",
        "test:overhang",
        "test:unknown",
    ]
    .map(BlockStateKey::simple)
    .to_vec();
    palette.push(BlockStateKey::new(
        "minecraft:water",
        [("level".into(), "6".into())].into(),
    ));
    palette.push(BlockStateKey::new(
        "minecraft:oak_slab",
        [("waterlogged".into(), "true".into())].into(),
    ));
    let mut seed = 0x1234abcd_u32;
    let mut values = |n| {
        (0..n)
            .map(|_| {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                (seed >> 16) % palette.len() as u32
            })
            .collect::<Vec<_>>()
    };
    for x in [-4, -29_000_000, 29_000_000] {
        let scene = support::scene(vec![
            support::region_states("base", [x, -2, -x], [7, 4, 6], &palette, &values(168)),
            support::region_states(
                "overlay",
                [x + 2, -1, 2 - x],
                [3, 3, 3],
                &palette,
                &values(27),
            ),
        ]);
        let mesh = build_mesh(&scene, &catalog, &MeshLimits::default()).unwrap();
        if x == -4 {
            compare_entities(scene.clone());
        }
        for (width, yaw, elevation, zoom, supersample, threads) in [
            (97, 45., 30., 1., 2, 3),
            (31, 0., 0., 1., 1, 1),
            (13, 90., 0., 0.4, 1, 1),
            (29, 89.99999, 0.001, 0.7, 1, 2),
            (65, 127., -23., 2., 3, 1),
            (1, 90., 89.9, 1., 2, 1),
        ] {
            let options = RenderOptions {
                width,
                padding: 0.,
                height: width * 3 / 4 + 1,
                yaw,
                elevation,
                camera_zoom: Some(zoom),
                supersample,
                precision: if width == 65 {
                    RenderPrecision::Fast
                } else {
                    RenderPrecision::Exact
                },
                threads,
                ..Default::default()
            };
            let mut old = StreamingRenderer::new(&scene, &options, Some(&textures)).unwrap();
            old.render_pages(&mesh.pages).unwrap();
            let expected = old.finish().unwrap();
            let (actual, _) =
                StreamingRenderer::pull(&scene, &options, &catalog, &textures, None).unwrap();
            if let Some(i) = actual
                .rgba
                .as_chunks::<4>()
                .0
                .iter()
                .zip(expected.rgba.as_chunks::<4>().0)
                .position(|(a, b)| a != b)
            {
                assert_eq!(
                    &actual.rgba[i * 4..i * 4 + 4],
                    &expected.rgba[i * 4..i * 4 + 4],
                    "x={x}, yaw={yaw}, pixel={i}"
                );
            }
            assert_eq!(actual.rgba.len(), expected.rgba.len());
        }
    }
}

fn compare_entities(mut scene: blockscope_scene::Scene) {
    use blockscope_entity_mesh::prepare_scene_stream;
    use blockscope_material::{AssetSource, MaterialSet};
    use blockscope_nbt::{NbtCompound, NbtValue};
    use blockscope_scene::{BlockEntity, Entity};
    use std::ops::ControlFlow;
    let dir = tempfile::tempdir().unwrap();
    support::pack(dir.path());
    let font = dir.path().join("assets/minecraft/font");
    std::fs::create_dir_all(&font).unwrap();
    std::fs::write(font.join("default.json"), r#"{"providers":[]}"#).unwrap();
    let mut source = AssetSource::new();
    source.add_dir(dir.path()).unwrap();
    let materials = MaterialSet::open(source).unwrap();
    let mut region = support::region(
        "details",
        [-4, -2, 4],
        [4, 1, 1],
        &["minecraft:stone", "minecraft:oak_sign", "minecraft:water"],
        &[0, 1, 2, 0],
    );
    let mut sign = NbtCompound::default();
    sign.insert("Text1".into(), NbtValue::String("AB".into()));
    region.block_entities.push(BlockEntity {
        id: "minecraft:sign".into(),
        local_pos: [1, 0, 0],
        data: sign,
    });
    for (id, pos, name) in [
        ("block_display", [0., 0., 6.], "stone"),
        ("block_display", [0., 0., 6.], "dirt"),
        ("block_display", [1., 0., 6.], "red_stained_glass"),
        ("block_display", [1., 0., 6.], "blue_stained_glass"),
        ("block_display", [0., 0., 2.], "stone"),
        ("text_display", [2., 1., 7.], "AB"),
        ("armor_stand", [3., 0., 6.], ""),
        ("item_display", [4., 0., 6.], "stone"),
    ] {
        let mut data = NbtCompound::default();
        let mut state = NbtCompound::default();
        state.insert("Name".into(), NbtValue::String(format!("minecraft:{name}")));
        state.insert("id".into(), NbtValue::String(format!("minecraft:{name}")));
        data.insert("block_state".into(), NbtValue::Compound(state.clone()));
        data.insert("item".into(), NbtValue::Compound(state));
        if id == "text_display" {
            data.insert("text".into(), NbtValue::String(name.into()));
            data.insert("billboard".into(), NbtValue::String("center".into()));
        }
        region.entities.push(Entity {
            id: format!("minecraft:{id}"),
            local_pos: pos,
            rotation: [0.; 2],
            motion: None,
            data,
        });
    }
    scene.regions.push(region);
    let scene = support::scene(scene.regions);
    let prepared = prepare_scene_stream(
        &scene,
        Some(&materials),
        &MeshLimits::default(),
        Default::default(),
    )
    .unwrap();
    for (yaw, elevation) in [(0., 0.), (45., 30.), (180., 0.)] {
        let options = RenderOptions {
            width: 257,
            height: 192,
            yaw,
            elevation,
            supersample: 2,
            ..Default::default()
        };
        let mut old = StreamingRenderer::new(&scene, &options, Some(&prepared.textures)).unwrap();
        let _ = prepared
            .try_stream_pages(None, |pages| {
                old.render_pages(&pages).unwrap();
                ControlFlow::<()>::Continue(())
            })
            .unwrap();
        let expected = old.finish().unwrap();
        let (actual, _) = StreamingRenderer::pull_prepared(&options, &prepared, None).unwrap();
        for (i, (a, b)) in actual
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .zip(expected.rgba.as_chunks::<4>().0)
            .enumerate()
        {
            assert_eq!(a, b, "entities yaw={yaw} pixel={i}");
        }
    }
}

thread_local! { pub(crate) static WORK: std::cell::Cell<[u64;6]> = const { std::cell::Cell::new([0;6]) }; }
pub(crate) mod work;

fn glass_pack(alpha: u8) -> (tempfile::TempDir, blockscope_material::MaterialSet) {
    let dir = tempfile::tempdir().unwrap();
    support::pack(dir.path());
    let root = dir.path().join("assets/minecraft");
    for (name, rgba) in [
        ("red_stained_glass", [255, 0, 0, alpha]),
        ("blue_stained_glass", [0, 0, 255, alpha]),
    ] {
        std::fs::write(
            root.join(format!("blockstates/{name}.json")),
            format!(r#"{{"variants":{{"":{{"model":"block/{name}"}}}}}}"#),
        )
        .unwrap();
        std::fs::write(
            root.join(format!("models/block/{name}.json")),
            format!(r#"{{"parent":"block/cube_all","textures":{{"all":"block/{name}"}}}}"#),
        )
        .unwrap();
        let file = std::fs::File::create(root.join(format!("textures/block/{name}.png"))).unwrap();
        let mut enc = png::Encoder::new(file, 16, 16);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        enc.write_header()
            .unwrap()
            .write_image_data(&rgba.repeat(256))
            .unwrap();
    }
    let mut source = blockscope_material::AssetSource::new();
    source.add_dir(dir.path()).unwrap();
    (dir, blockscope_material::MaterialSet::open(source).unwrap())
}

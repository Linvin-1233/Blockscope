use super::*;
use blockscope_entity_mesh::PreparedSceneStream;

#[path = "stream/capture.rs"]
mod capture;

#[test]
fn filtered_stream_shares_dense_pages_without_changing_order_or_page_accounting() {
    let mut region = scene("minecraft:stone", false, false).regions.remove(0);
    region.origin = [0; 3];
    region.size = [12 * 16, 16, 16];
    region.states = PackedIndices::from_values(1, &vec![0; 12 * 4096]).unwrap();
    let scene = Scene::new(Default::default(), vec![region], vec![]).unwrap();
    let options = ScenePreparationOptions {
        threads: 12,
        ..Default::default()
    };
    let limits = MeshLimits {
        max_pages: 12,
        ..Default::default()
    };
    let stream = prepare_scene_stream(&scene, None, &limits, options).unwrap();
    let mut expected = Vec::new();
    let reference = stream
        .try_stream_pages(None, |pages| {
            expected.extend(pages);
            ControlFlow::<()>::Continue(())
        })
        .unwrap();
    let progress = std::sync::Mutex::new(Vec::new());
    let mut fragments = Vec::new();
    let actual = stream
        .try_stream_pages_with_filter(
            Some(&|done, total| progress.lock().unwrap().push((done, total))),
            Some(&|_| true),
            |pages| {
                fragments.extend(pages);
                ControlFlow::<()>::Continue(())
            },
        )
        .unwrap();
    assert!(
        fragments.len() > expected.len(),
        "dense pages stayed serial"
    );
    assert_eq!(actual, reference);
    assert_eq!(progress.into_inner().unwrap().last(), Some(&(12, 12)));
    let faces = |pages: Vec<blockscope_mesh::MeshPage>| {
        pages
            .into_iter()
            .flat_map(|page| page.quads.into_iter().map(move |quad| (page.origin, quad)))
    };
    assert!(faces(fragments).eq(faces(expected)));
}

#[test]
fn replay_statistics_are_independent_of_edits_to_the_public_report() {
    let scene = scene("minecraft:air", true, false);
    let mut stream =
        prepare_scene_stream(&scene, None, &Default::default(), Default::default()).unwrap();
    stream.report.entities = Default::default();
    let mut emitted = 0;
    let stats = stream
        .try_stream_pages(None, |batch| {
            emitted += batch.iter().map(|p| p.quads.len() as u64).sum::<u64>();
            ControlFlow::<()>::Continue(())
        })
        .unwrap()
        .continue_value()
        .unwrap();
    assert!(emitted > 0);
    assert_eq!(stats.quads, emitted);
    assert_eq!(stats.vertices, emitted * 4);
    assert_eq!(stats.pages, 1);
}

#[test]
fn block_and_entity_geometry_share_quad_vertex_and_page_budgets() {
    let scene = scene("minecraft:stone", true, false);
    let options = ScenePreparationOptions {
        threads: 1,
        ..Default::default()
    };
    let baseline = prepare_scene_mesh(&scene, None, &MeshLimits::default(), options, None).unwrap();
    let quads = baseline.mesh.statistics.quads as usize;
    let vertices = baseline.mesh.statistics.vertices as usize;
    let pages = baseline.mesh.pages.len();
    let stream = |limits: &MeshLimits| -> Result<MeshStatistics, ScenePreparationError> {
        let prepared = prepare_scene_stream(&scene, None, limits, options)?;
        let result = prepared.try_stream_pages(None, |_| ControlFlow::<()>::Continue(()))?;
        Ok(result.continue_value().unwrap())
    };
    for limits in [
        MeshLimits {
            max_quads: quads - 1,
            ..MeshLimits::default()
        },
        MeshLimits {
            max_vertices: vertices - 1,
            ..MeshLimits::default()
        },
    ] {
        let error = prepare_scene_mesh(&scene, None, &limits, options, None)
            .err()
            .unwrap();
        assert_eq!(stream(&limits).unwrap_err().code, error.code);
    }
    let page_limits = MeshLimits {
        max_pages: pages - 1,
        ..MeshLimits::default()
    };
    let error = prepare_scene_stream(&scene, None, &page_limits, options)
        .err()
        .expect("the entity page leaves no room for the block page during preparation");
    assert_eq!(error.code, "PAGE_LIMIT_EXCEEDED");
    let exact = MeshLimits {
        max_quads: quads,
        max_vertices: vertices,
        max_pages: pages,
    };
    let prepared = prepare_scene_mesh(&scene, None, &exact, options, None).unwrap();
    assert_eq!(stream(&exact).unwrap(), prepared.mesh.statistics);
    assert_eq!(prepared.mesh.statistics.quads, quads as u64);
    assert_eq!(prepared.mesh.statistics.vertices, vertices as u64);
}

#[test]
fn stream_page_preflight_counts_occupied_pages_instead_of_region_extents() {
    let mut region = scene("minecraft:air", false, false).regions.remove(0);
    region.size = [33, 1, 1];
    region
        .palette
        .push(BlockStateKey::simple("minecraft:stone"));
    let mut cells = [0; 33];
    cells[1..3].fill(1);
    region.states = PackedIndices::from_values(1, &cells).unwrap();
    let sparse = Scene::new(Default::default(), vec![region], vec![]).unwrap();
    let options = ScenePreparationOptions::default();
    let limits = MeshLimits {
        max_pages: 1,
        ..MeshLimits::default()
    };
    let prepared = prepare_scene_stream(&sparse, None, &limits, options).unwrap();
    let stats = prepared
        .try_stream_pages(None, |_| ControlFlow::<()>::Continue(()))
        .unwrap()
        .continue_value()
        .unwrap();
    assert_eq!(stats.pages, 1);

    let mut region = sparse.regions[0].clone();
    cells[17] = 1;
    region.states = PackedIndices::from_values(1, &cells).unwrap();
    let over_limit = Scene::new(Default::default(), vec![region], vec![]).unwrap();
    let error = prepare_scene_stream(&over_limit, None, &limits, options)
        .err()
        .expect("the second occupied page must fail during preparation");
    assert_eq!(error.code, "PAGE_LIMIT_EXCEEDED");

    let mut region = over_limit.regions[0].clone();
    region.size[0] = 0;
    region.states = PackedIndices::from_values(1, &[]).unwrap();
    let empty = Scene::new(Default::default(), vec![region], vec![]).unwrap();
    let zero = MeshLimits {
        max_pages: 0,
        ..limits
    };
    let prepared = prepare_scene_stream(&empty, None, &zero, options).unwrap();
    let stats = prepared
        .try_stream_pages(None, |_| ControlFlow::<()>::Continue(()))
        .unwrap()
        .continue_value()
        .unwrap();
    assert_eq!(stats.pages, 0);
}

#[test]
fn stream_keeps_empty_fluid_and_static_overhang_pages() {
    for block in ["minecraft:air", "minecraft:water", "minecraft:red_banner"] {
        let scene = scene(block, false, false);
        let options = ScenePreparationOptions {
            threads: 2,
            max_texture_bytes: 0,
            mesh: MeshBuildOptions {
                quantize_positions: true,
                ..Default::default()
            },
            ..Default::default()
        };
        let full = prepare_scene_mesh(&scene, None, &Default::default(), options, None).unwrap();
        compare_stream(&scene, None, options, &full);
    }
}

#[test]
fn stream_orders_entities_signs_and_remote_detail_faces_by_layer_then_origin() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("assets/minecraft");
    std::fs::create_dir_all(root.join("font")).unwrap();
    std::fs::create_dir_all(root.join("textures/font")).unwrap();
    std::fs::write(
        root.join("font/default.json"),
        r#"{"providers":[{"type":"bitmap","file":"minecraft:font/test.png","ascent":1,"height":1,"chars":["A"]}]}"#,
    ).unwrap();
    write_pixel(root.join("textures/font/test.png"), 128);
    std::fs::create_dir_all(root.join("textures/entity/experience")).unwrap();
    write_pixel(
        root.join("textures/entity/experience/experience_orb.png"),
        222,
    );
    let mut source = AssetSource::new();
    source.add_dir(dir.path()).unwrap();
    let materials = MaterialSet::open(source).unwrap();
    let mut mixed = scene("minecraft:oak_sign", true, true);
    mixed.regions[0].block_entities[0]
        .data
        .insert("Text1".into(), NbtValue::String("A".into()));
    capture::check_sign_faces(&materials, &mixed.regions[0].block_entities[0]);
    let mut orb = mixed.regions[0].entities[0].clone();
    orb.local_pos = [-0.5, 0.5, 0.5];
    orb.id = "minecraft:experience_orb".into();
    let mut other = orb.clone();
    other.local_pos[0] -= 0.5;
    mixed.regions[0].entities.extend([orb, other]);
    mixed.metadata.original_origin = Some([0; 3]);
    let mut markers = scene("minecraft:test_instance_block", false, true)
        .regions
        .remove(0);
    markers.origin = [32, 0, 0];
    markers.name = "markers".into();
    let marker = &mut markers.block_entities[0];
    marker.id = "minecraft:test_instance_block".into();
    let errors = [32, -48, 33].map(|x| {
        let mut error = NbtCompound::default();
        error.insert("pos".into(), NbtValue::IntArray(vec![x, 1, 1]));
        error.insert("text".into(), NbtValue::String("label".into()));
        NbtValue::Compound(error)
    });
    marker.data.insert(
        "errors".into(),
        NbtValue::List(NbtList::new(NbtTagType::Compound, errors.into())),
    );
    mixed.regions.push(markers);
    let mixed = Scene::new(mixed.metadata, mixed.regions, vec![]).unwrap();
    let options = ScenePreparationOptions {
        threads: 2,
        mesh: MeshBuildOptions::GREEDY,
        ..Default::default()
    };
    let full =
        prepare_scene_mesh(&mixed, Some(&materials), &Default::default(), options, None).unwrap();
    assert_eq!(full.report.entities.rendered_block_entities, 1);
    assert_eq!(full.report.entities.billboards, 2);
    let shared_page = full
        .mesh
        .pages
        .iter()
        .find(|p| {
            p.quads
                .iter()
                .any(|q| q.billboard != blockscope_mesh::BillboardMode::None)
        })
        .unwrap();
    assert_eq!(
        full.textures
            .get(shared_page.quads[0].texture)
            .unwrap()
            .rgba,
        [222; 4]
    );
    assert_ne!(
        shared_page.quads.last().unwrap().texture,
        shared_page.quads[0].texture
    );
    compare_stream(&mixed, Some(&materials), options, &full);
    let stream =
        prepare_scene_stream(&mixed, Some(&materials), &Default::default(), options).unwrap();
    let mut calls = 0;
    let result = stream.try_stream_pages(None, |_| {
        calls += 1;
        ControlFlow::Break("stop at blocks")
    });
    assert_eq!(result.unwrap(), ControlFlow::Break("stop at blocks"));
    assert_eq!(calls, 1);
}

#[test]
fn parallel_supplement_matches_serial_batches_and_first_limit_across_record_splits() {
    let mut scene = scene("minecraft:air", true, false);
    let region = &mut scene.regions[0];
    let example = region.entities.pop().unwrap();
    // Interleave origins in source order. The records on each page emit multiple
    // faces and the 4096-face replay cuts can fall inside a model.
    for i in 0..769 {
        let mut entity = example.clone();
        entity.local_pos = [(i % 3) as f64 * 32.0, i as f64 / 256.0, 0.25];
        if i % 53 == 0 {
            entity.data.insert("Glowing".into(), NbtValue::Byte(1));
        }
        region.entities.push(entity);
    }
    let prepare = |threads, limits: &MeshLimits| {
        prepare_scene_stream(
            &scene,
            None,
            limits,
            ScenePreparationOptions {
                threads,
                ..Default::default()
            },
        )
    };
    let serial = prepare(1, &MeshLimits::default()).unwrap();
    let parallel = prepare(4, &MeshLimits::default()).unwrap();
    assert_eq!(serial.report.entities, parallel.report.entities);
    assert_eq!(serial.report.diagnostics, parallel.report.diagnostics);
    assert_eq!(serial.render_bounds, parallel.render_bounds);
    assert_eq!(serial.requires_cpu, parallel.requires_cpu);
    let mut expected = Vec::new();
    assert_eq!(
        serial
            .try_stream_supplement(|batch| {
                expected.push(batch);
                ControlFlow::<()>::Continue(())
            })
            .unwrap(),
        ControlFlow::Continue(())
    );
    let mut expected = expected.into_iter();
    let first = expected.next().unwrap();
    let stopped = parallel.try_stream_supplement(ControlFlow::Break).unwrap();
    assert_eq!(stopped.break_value().unwrap(), first);
    let mut expected = std::iter::once(first).chain(expected);
    let all = parallel
        .try_stream_supplement(|batch| {
            assert_eq!(batch, expected.next().unwrap());
            ControlFlow::<()>::Continue(())
        })
        .unwrap();
    assert_eq!(all, ControlFlow::Continue(()));
    assert!(expected.next().is_none());

    let faces = serial.report.entities.quads as usize;
    for limits in [
        MeshLimits {
            max_quads: faces - 1,
            max_vertices: (faces - 2) * 4 + 3,
            ..Default::default()
        },
        MeshLimits {
            max_quads: faces - 1,
            max_vertices: (faces - 1) * 4,
            ..Default::default()
        },
        MeshLimits {
            max_pages: 2,
            max_quads: faces / 2,
            ..Default::default()
        },
    ] {
        let first = prepare(1, &limits).err().unwrap();
        let other = prepare(4, &limits).err().unwrap();
        let captured = PreparedSceneStream::prepare_with_faces(
            &scene,
            None,
            &limits,
            ScenePreparationOptions {
                threads: 4,
                ..Default::default()
            },
            |_: &mut (), _, _| true,
            |_, ()| true,
        )
        .err()
        .unwrap();
        assert_eq!((first.code, &first.message), (other.code, &other.message));
        assert_eq!(
            (first.code, first.message),
            (captured.code, captured.message)
        );
    }
}

#[test]
fn one_logical_page_streams_in_bounded_batches_and_stops_before_the_next_batch() {
    let mut entities = scene("minecraft:air", true, false);
    let mut entity = entities.regions[0].entities[0].clone();
    entity.local_pos = [1.0; 3];
    entities.regions[0].entities = vec![entity; 512];
    check_dense_page(entities, None);

    let mut details = scene("minecraft:spawner", false, true);
    let mut preview = NbtCompound::default();
    preview.insert("id".into(), NbtValue::String("minecraft:zombie".into()));
    let mut spawn = NbtCompound::default();
    spawn.insert("entity".into(), NbtValue::Compound(preview));
    let mut block = details.regions[0].block_entities[0].clone();
    block.id = "minecraft:mob_spawner".into();
    block
        .data
        .insert("SpawnData".into(), NbtValue::Compound(spawn));
    details.regions[0].block_entities = vec![block; 256];
    check_dense_page(details, None);
}

#[test]
fn dense_campfire_item_replays_in_bounded_batches_with_the_same_quota() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("assets/minecraft");
    std::fs::create_dir_all(root.join("models/item")).unwrap();
    std::fs::create_dir_all(root.join("textures/item")).unwrap();
    write_pixel(root.join("textures/item/witness.png"), 128);
    let element = serde_json::json!({
        "from": [0, 0, 0], "to": [16, 16, 16],
        "faces": {
            "down": {"texture": "#all"}, "up": {"texture": "#all"},
            "north": {"texture": "#all"}, "south": {"texture": "#all"},
            "west": {"texture": "#all"}, "east": {"texture": "#all"}
        }
    });
    let model = serde_json::json!({
        "textures": {"all": "minecraft:item/witness"},
        "elements": vec![element; 5462]
    });
    std::fs::write(root.join("models/item/witness.json"), model.to_string()).unwrap();
    let mut source = AssetSource::new();
    source.add_dir(dir.path()).unwrap();
    let materials = MaterialSet::open(source).unwrap();

    let mut scene = scene("minecraft:campfire", false, true);
    let region = &mut scene.regions[0];
    region.data_version = 3463;
    let block = &mut region.block_entities[0];
    block.id = "minecraft:campfire".into();
    let mut item = NbtCompound::default();
    item.insert("id".into(), NbtValue::String("minecraft:witness".into()));
    item.insert("Count".into(), NbtValue::Byte(1));
    item.insert("Slot".into(), NbtValue::Byte(0));
    block.data.insert(
        "Items".into(),
        NbtValue::List(NbtList {
            element_type: NbtTagType::Compound,
            values: vec![NbtValue::Compound(item)],
        }),
    );
    let options = ScenePreparationOptions::default();
    for limits in [
        MeshLimits {
            max_quads: 32_771,
            ..Default::default()
        },
        MeshLimits {
            max_vertices: 32_772 * 4 - 1,
            ..Default::default()
        },
    ] {
        let error = prepare_scene_stream(&scene, Some(&materials), &limits, options)
            .err()
            .expect("campfire items must count toward the cumulative limits");
        assert_eq!(error.code, "ENTITY_MESH_LIMIT");
    }
    assert_eq!(check_dense_page(scene, Some(&materials)), 32_772);
}

fn check_dense_page(scene: Scene, materials: Option<&MaterialSet>) -> u64 {
    let options = ScenePreparationOptions::default();
    let full = prepare_scene_mesh(&scene, materials, &Default::default(), options, None).unwrap();
    assert_eq!(full.report.entities.pages, 1);
    let limits = MeshLimits {
        max_pages: full.mesh.pages.len(),
        max_quads: full.mesh.statistics.quads as usize,
        max_vertices: full.mesh.statistics.vertices as usize,
    };
    let stream = prepare_scene_stream(&scene, materials, &limits, options).unwrap();
    assert_eq!(stream.report.entities, full.report.entities);
    let base_pages = full.mesh.pages.len() - 1;
    let mut calls = 0;
    let flow = stream
        .try_stream_pages(None, |_| {
            calls += 1;
            if calls > base_pages {
                ControlFlow::Break(123)
            } else {
                ControlFlow::Continue(())
            }
        })
        .unwrap();
    assert_eq!(flow, ControlFlow::Break(123));
    assert_eq!(calls, base_pages + 1);
    let dense = full.mesh.pages.last().unwrap();
    let mut expected = dense.quads.iter();
    let mut batches = 0;
    let flow = stream
        .try_stream_pages(None, |batch| {
            batches += 1;
            if batches <= base_pages {
                assert_eq!(batch, full.mesh.pages[..base_pages]);
                return ControlFlow::Continue(());
            }
            assert!(batch.iter().map(|p| p.quads.len()).sum::<usize>() <= 4096);
            for page in batch {
                assert_eq!(page.origin, dense.origin);
                for quad in &page.quads {
                    let reference = expected.next().unwrap();
                    assert_eq!(page.quad_positions(quad), reference.positions(dense));
                    assert_eq!(page.quad_normal(quad), reference.normal(dense));
                    assert_eq!(quad.uvs, reference.uvs);
                    assert_eq!(quad.color, reference.color);
                    assert_eq!(quad.texture, reference.texture);
                    assert_eq!(quad.layer, reference.layer);
                }
            }
            ControlFlow::<()>::Continue(())
        })
        .unwrap();
    assert!(batches > base_pages + 1);
    assert_eq!(expected.next(), None);
    assert_eq!(flow, ControlFlow::Continue(full.mesh.statistics));
    full.report.entities.quads
}

#[test]
fn stream_suppresses_overhanging_base_preserves_water_and_replays_without_assets() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("assets/minecraft");
    for path in [
        "blockstates",
        "models/block",
        "textures/entity",
        "textures/block",
    ] {
        std::fs::create_dir_all(root.join(path)).unwrap();
    }
    std::fs::write(
        root.join("blockstates/player_head.json"),
        r#"{"variants":{"":{"model":"minecraft:block/tall"}}}"#,
    )
    .unwrap();
    std::fs::write(
        root.join("models/block/tall.json"),
        r##"{"textures":{"all":"block/tall"},"elements":[{"from":[0,0,0],"to":[16,32,16],"faces":{"up":{"texture":"#all"}}}]}"##,
    ).unwrap();
    for (path, value) in [("entity/skin", 123), ("block/tall", 255)] {
        write_pixel(root.join(format!("textures/{path}.png")), value);
    }
    let mut source = AssetSource::new();
    source.add_dir(dir.path()).unwrap();
    let materials = MaterialSet::open(source).unwrap();
    let mut scene = scene("minecraft:player_head", false, true);
    let region = &mut scene.regions[0];
    region.palette[0]
        .properties
        .insert("waterlogged".into(), "true".into());
    region.block_entities[0].id = "minecraft:skull".into();
    let mut profile = NbtCompound::default();
    profile.insert(
        "texture".into(),
        NbtValue::String("minecraft:entity/skin".into()),
    );
    region.block_entities[0]
        .data
        .insert("profile".into(), NbtValue::Compound(profile));
    let mut options = ScenePreparationOptions {
        max_texture_bytes: 7,
        mesh: MeshBuildOptions {
            structured: true,
            ..Default::default()
        },
        ..Default::default()
    };
    assert_eq!(
        prepare_scene_stream(&scene, Some(&materials), &Default::default(), options)
            .err()
            .unwrap()
            .code,
        "ASSET_LIMIT"
    );
    options.max_texture_bytes = 8;
    let full =
        prepare_scene_mesh(&scene, Some(&materials), &Default::default(), options, None).unwrap();
    assert_eq!(full.render_bounds.max_exclusive[1], 1);
    assert!(full.mesh.statistics.quads > full.report.entities.quads);
    let stream =
        prepare_scene_stream(&scene, Some(&materials), &Default::default(), options).unwrap();
    drop(materials);
    drop(dir);
    assert_eq!(stream.render_bounds, full.render_bounds);
    assert!(!stream.requires_cpu);
    assert_eq!(stream.textures.get(1).unwrap().rgba, [123; 4]);
    for _ in 0..2 {
        let mut pages = Vec::new();
        let flow = stream
            .try_stream_pages(None, |batch| {
                pages.extend(batch);
                ControlFlow::<()>::Continue(())
            })
            .unwrap();
        assert_eq!(pages, full.mesh.pages);
        assert_eq!(flow, ControlFlow::Continue(full.mesh.statistics.clone()));
    }
}

#[test]
fn stream_requires_cpu_for_used_dragon_texture_passes() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir
        .path()
        .join("assets/minecraft/textures/entity/enderdragon");
    std::fs::create_dir_all(&root).unwrap();
    for name in ["dragon", "dragon_eyes"] {
        write_pixel(root.join(format!("{name}.png")), 255);
    }
    let mut source = AssetSource::new();
    source.add_dir(dir.path()).unwrap();
    let materials = MaterialSet::open(source).unwrap();
    let mut scene = scene("minecraft:air", true, false);
    scene.regions[0].entities[0].id = "minecraft:ender_dragon".into();
    let full = prepare_scene_mesh(
        &scene,
        Some(&materials),
        &Default::default(),
        Default::default(),
        None,
    )
    .unwrap();
    assert!(!full.mesh.has_billboards());
    assert!(full.textures.has_entity_texture_passes());
    compare_stream(&scene, Some(&materials), Default::default(), &full);
    scene.regions[0]
        .entities
        .extend(capture::display_scene(512).regions.remove(0).entities);
    assert!(capture::rejected_capture(&scene, Some(&materials)).requires_cpu);
}

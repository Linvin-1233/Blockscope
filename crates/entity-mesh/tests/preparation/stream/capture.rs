use super::*;

pub(super) fn check_sign_faces(materials: &MaterialSet, sign: &BlockEntity) {
    let mut signs = scene("minecraft:oak_sign", false, false);
    let region = &mut signs.regions[0];
    region.size = [512, 1, 1];
    region.states = PackedIndices::from_values(1, &[0; 512]).unwrap();
    region.block_entities = (0..512)
        .map(|x| BlockEntity {
            local_pos: [x, 0, 0],
            ..sign.clone()
        })
        .collect();
    let signs = Scene::new(signs.metadata, signs.regions, vec![]).unwrap();
    let mut count = 0;
    let (stream, complete) = PreparedSceneStream::prepare_with_faces(
        &signs,
        Some(materials),
        &Default::default(),
        ScenePreparationOptions {
            threads: 2,
            ..Default::default()
        },
        |run: &mut u64, _, _| {
            *run += 1;
            true
        },
        |_, run| {
            count += run;
            true
        },
    )
    .unwrap();
    assert!(complete);
    assert_eq!(count, stream.report.entities.quads);
    assert!(count >= 512);
}

pub(super) fn display_scene(count: usize) -> Scene {
    let mut scene = scene("minecraft:air", true, false);
    let region = &mut scene.regions[0];
    let mut display = region.entities[0].clone();
    display.id = "minecraft:block_display".into();
    let mut state = NbtCompound::default();
    state.insert("Name".into(), NbtValue::String("minecraft:stone".into()));
    display
        .data
        .insert("block_state".into(), NbtValue::Compound(state));
    for i in 0..count {
        display.local_pos = [((i / 5) % 3) as f64 * 32., i as f64 / 256., 0.25];
        region.entities.push(display.clone());
    }
    scene
}

#[test]
fn face_capture_keeps_source_order_and_matches_supplement_replay() {
    // Cross both group and window boundaries. An invalid saved block entity
    // needs a detail audit but adds no geometry.
    let mut scene = display_scene(2051);
    scene.regions[0].block_entities.push(BlockEntity {
        id: "minecraft:unknown".into(),
        local_pos: [0; 3],
        data: Default::default(),
    });
    assert!(blockscope_entity_mesh::has_block_entity_details(&scene));
    type Face = ([i32; 3], [[f32; 3]; 4]);
    let mut captured = Vec::new();
    let mut origins = Vec::new();
    let (stream, complete) = PreparedSceneStream::prepare_with_faces(
        &scene,
        None,
        &Default::default(),
        ScenePreparationOptions {
            threads: 4,
            ..Default::default()
        },
        |run: &mut Vec<Face>, origin, quad| {
            let positions = quad
                .positions
                .map(|p| std::array::from_fn(|a| (p[a] - f64::from(origin[a])) as f32));
            run.push((origin, positions));
            true
        },
        |origin, run| {
            assert!(run.iter().all(|(page, _)| *page == origin));
            origins.push(origin);
            captured.extend(run);
            true
        },
    )
    .unwrap();
    assert!(complete);
    assert_eq!(
        stream.report.entities.rendered,
        scene.regions[0].entities.len() as u64
    );
    assert_eq!(captured.len() as u64, stream.report.entities.quads);
    assert!(origins.len() < scene.regions[0].entities.len());
    origins.dedup();
    let region = &scene.regions[0];
    let mut expected: Vec<[i32; 3]> = region
        .entities
        .iter()
        .map(|entity| {
            std::array::from_fn(|a| {
                let world = entity.local_pos[a] + region.origin[a] as f64;
                (world.floor() as i32).div_euclid(16) * 16
            })
        })
        .collect::<Vec<_>>();
    expected.dedup();
    assert_eq!(origins, expected);

    captured.sort_by_key(|(origin, _)| *origin);
    let mut captured = captured.into_iter();
    let replay = stream
        .try_stream_supplement(|batch| {
            for page in batch {
                for quad in &page.quads {
                    assert_eq!(captured.next(), Some((page.origin, quad.positions(&page))));
                }
            }
            ControlFlow::<()>::Continue(())
        })
        .unwrap();
    assert_eq!(replay, ControlFlow::Continue(()));
    assert!(captured.next().is_none());
}

#[test]
fn repeated_poses_keep_each_placements_rounding_and_diagnostics() {
    let mut scene = scene("minecraft:air", true, false);
    let region = &mut scene.regions[0];
    let mut stand = region.entities.pop().unwrap();
    stand.id = "minecraft:armor_stand".into();
    for i in 0..513 {
        stand.rotation[0] = if i % 2 == 0 { 37.0 } else { -11.0 };
        stand.local_pos = [i as f64 / 51.3, 0.125, -i as f64 / 97.0];
        stand.data.insert("TileX".into(), NbtValue::Int(i));
        stand
            .data
            .insert("ShowArms".into(), NbtValue::Byte((i % 3 == 0) as i8));
        stand
            .data
            .insert("Glowing".into(), NbtValue::Byte((i % 19 == 0) as i8));
        region.entities.push(stand.clone());
    }
    let reference =
        prepare_scene_stream(&scene, None, &Default::default(), Default::default()).unwrap();
    let mut captured = Vec::new();
    let (stream, complete) = PreparedSceneStream::prepare_with_faces(
        &scene,
        None,
        &Default::default(),
        ScenePreparationOptions {
            threads: 2,
            ..Default::default()
        },
        |run: &mut Vec<([i32; 3], [[u32; 3]; 4])>, origin, quad| {
            let positions = quad.positions.map(|point| {
                std::array::from_fn(|a| ((point[a] - f64::from(origin[a])) as f32).to_bits())
            });
            run.push((origin, positions));
            true
        },
        |_, run| {
            captured.extend(run);
            true
        },
    )
    .unwrap();
    assert!(complete);
    assert_eq!(stream.report.diagnostics, reference.report.diagnostics);
    assert_eq!(stream.report.entities, reference.report.entities);
    assert_eq!(stream.render_bounds, reference.render_bounds);
    captured.sort_by_key(|(origin, _)| *origin);
    let mut captured = captured.into_iter();
    let replay = reference
        .try_stream_supplement(|batch| {
            for page in batch {
                for quad in &page.quads {
                    let positions = quad.positions(&page).map(|p| p.map(f32::to_bits));
                    assert_eq!(captured.next(), Some((page.origin, positions)));
                }
            }
            ControlFlow::<()>::Continue(())
        })
        .unwrap();
    assert_eq!(replay, ControlFlow::Continue(()));
    assert!(captured.next().is_none());
}

#[test]
fn serial_preparation_never_starts_face_capture() {
    for (count, threads) in [(512, 1), (64, 4)] {
        let scene = display_scene(count);
        let (stream, complete) = PreparedSceneStream::prepare_with_faces(
            &scene,
            None,
            &Default::default(),
            ScenePreparationOptions {
                threads,
                ..Default::default()
            },
            |_: &mut (), _, _| panic!("serial preparation must not emit capture runs"),
            |_, ()| panic!("serial preparation must not merge capture runs"),
        )
        .unwrap();
        assert!(!complete);
        assert!(stream.report.entities.quads > 0);
    }
}

#[test]
fn capture_reports_the_first_exhausted_budget_within_a_run() {
    let scene = display_scene(512);
    for (pages, expected) in [(0, "0 pages"), (1, "7 vertices")] {
        let limits = MeshLimits {
            max_pages: pages,
            max_quads: 2,
            max_vertices: 7,
        };
        let error = PreparedSceneStream::prepare_with_faces(
            &scene,
            None,
            &limits,
            ScenePreparationOptions {
                threads: 2,
                ..Default::default()
            },
            |_: &mut (), _, _| true,
            |_, ()| true,
        )
        .err()
        .unwrap();
        assert!(error.message.contains(expected), "{}", error.message);
    }
}

#[test]
fn face_capture_rejection_keeps_the_complete_stream() {
    let scene = display_scene(513);
    let options = ScenePreparationOptions {
        threads: 2,
        ..Default::default()
    };
    let reference = prepare_scene_stream(&scene, None, &Default::default(), options).unwrap();
    let mut expected = Vec::new();
    let replay = reference
        .try_stream_supplement(|pages| {
            expected.push(pages);
            ControlFlow::<()>::Continue(())
        })
        .unwrap();
    assert_eq!(replay, ControlFlow::Continue(()));
    for reject_emit in [true, false] {
        let mut merges = 0;
        let (stream, complete) = PreparedSceneStream::prepare_with_faces(
            &scene,
            None,
            &Default::default(),
            options,
            |_: &mut (), _, _| !reject_emit,
            |_, ()| {
                merges += 1;
                false
            },
        )
        .unwrap();
        assert!(!complete);
        assert_eq!(merges, usize::from(!reject_emit));
        assert_eq!(stream.report.entities, reference.report.entities);
        assert_eq!(stream.report.diagnostics, reference.report.diagnostics);
        assert_eq!(stream.render_bounds, reference.render_bounds);
        let mut batches = expected.iter();
        let replay = stream
            .try_stream_supplement(|pages| {
                assert_eq!(Some(&pages), batches.next());
                ControlFlow::<()>::Continue(())
            })
            .unwrap();
        assert_eq!(replay, ControlFlow::Continue(()));
        assert!(batches.next().is_none());
    }
}

pub(super) fn rejected_capture<'a>(
    scene: &'a Scene,
    materials: Option<&MaterialSet>,
) -> PreparedSceneStream<'a> {
    let (stream, complete) = PreparedSceneStream::prepare_with_faces(
        scene,
        materials,
        &Default::default(),
        ScenePreparationOptions {
            threads: 2,
            ..Default::default()
        },
        |_: &mut (), _, quad| {
            assert_eq!(quad.billboard, blockscope_mesh::BillboardMode::None);
            true
        },
        |_, ()| true,
    )
    .unwrap();
    assert!(!complete);
    stream
}

#[test]
fn face_capture_excludes_billboards_and_extra_detail_faces() {
    let mut displays = display_scene(512);
    displays.regions[0].entities[1]
        .data
        .insert("billboard".into(), NbtValue::String("center".into()));
    let stream = rejected_capture(&displays, None);
    assert!(stream.report.entities.billboards > 0);

    let mut details = scene("minecraft:spawner", false, true);
    details.regions[0].entities = display_scene(512).regions.remove(0).entities;
    let mut preview = NbtCompound::default();
    preview.insert("id".into(), NbtValue::String("minecraft:zombie".into()));
    let mut spawn = NbtCompound::default();
    spawn.insert("entity".into(), NbtValue::Compound(preview));
    let block = &mut details.regions[0].block_entities[0];
    block.id = "minecraft:mob_spawner".into();
    block
        .data
        .insert("SpawnData".into(), NbtValue::Compound(spawn));
    let stream = rejected_capture(&details, None);
    assert_eq!(stream.report.entities.rendered_block_entities, 1);
}

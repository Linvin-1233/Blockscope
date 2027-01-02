use super::*;
use blockscope_nbt::{NbtCompound, NbtValue};

fn displays(slot: usize, n: usize, dragon: bool) -> Scene {
    let mut scene = terrain([1; 3], &[0]);
    let mut state = NbtCompound::default();
    state.insert("Name".into(), NbtValue::String(PALETTE[slot].into()));
    let mut data = NbtCompound::default();
    data.insert("block_state".into(), NbtValue::Compound(state));
    let mut add = |name: &str, local_pos, data| {
        scene.regions[0].entities.push(blockscope_scene::Entity {
            id: format!("minecraft:{name}"),
            local_pos,
            rotation: [0.; 2],
            motion: None,
            data,
        });
    };
    for i in 0..n {
        add("block_display", [0., 0., i as f64 / 512.], data.clone());
    }
    if dragon {
        add("ender_dragon", [40., 0., 0.], Default::default());
    }
    support::scene(scene.regions)
}

#[test]
fn distant_pass_preserves_display_early_exit() {
    let (dir, _) = glass_pack(240);
    let textures = dir.path().join("assets/minecraft/textures");
    let dragon = textures.join("entity/enderdragon");
    std::fs::create_dir_all(&dragon).unwrap();
    for name in ["dragon.png", "dragon_eyes.png"] {
        std::fs::copy(
            textures.join("block/red_stained_glass.png"),
            dragon.join(name),
        )
        .unwrap();
    }
    let mut source = blockscope_material::AssetSource::new();
    source.add_dir(dir.path()).unwrap();
    let m = blockscope_material::MaterialSet::open(source).unwrap();
    let tests = |dragon| {
        measure(displays(1, 192, dragon), &view(48, 48), Some(&m));
        WORK.get()[2]
    };
    let before = tests(false);
    let after = tests(true);
    assert!(before > 0 && after <= 2 * before, "{before} -> {after}");
}

#[test]
fn terrain_slices_do_not_repeat_display_preparation() {
    let (_dir, materials) = glass_pack(1);
    let projects = |depth| {
        let mut scene = terrain([2, 1, depth], &[3, 0].repeat(depth as usize));
        scene.regions[0].entities = displays(1, 80, false).regions.remove(0).entities;
        for e in &mut scene.regions[0].entities {
            e.local_pos = [0.5, 0., -1.];
        }
        measure(
            support::scene(scene.regions),
            &view(32, 16),
            Some(&materials),
        );
        let [_, _, _, projects, reverse, _] = WORK.get();
        assert!(reverse > 0 && projects > 0);
        projects
    };
    assert_eq!(projects(8), projects(128));
}

#[test]
fn faint_layers_keep_dragon_eyes_at_opaque_depth() {
    let (dir, _) = glass_pack(1);
    let dragon = dir
        .path()
        .join("assets/minecraft/textures/entity/enderdragon");
    std::fs::create_dir_all(&dragon).unwrap();
    support::write_test_texture(&dragon.join("dragon.png"));
    support::write_test_texture(&dragon.join("dragon_eyes.png"));
    let mut source = blockscope_material::AssetSource::new();
    source.add_dir(dir.path()).unwrap();
    let materials = blockscope_material::MaterialSet::open(source).unwrap();
    let mut scene = terrain([4; 3], &[0; 64]);
    let entities = &mut scene.regions[0].entities;
    *entities = displays(1, 24, false).regions.remove(0).entities;
    for e in &mut *entities {
        e.local_pos = [1.5, 2., 14.];
    }
    let mut stone = displays(3, 1, true).regions.remove(0).entities;
    stone[0].local_pos = [1.5, 2., 2.5];
    stone[1].local_pos = [2., 1.31, 2.];
    entities.extend(stone);
    let mut scene = support::scene(scene.regions);
    scene.metadata.minecraft_data_version = 3465;
    scene.regions[0].data_version = 3465;
    let prep = blockscope_entity_mesh::prepare_scene_stream(
        &scene,
        Some(&materials),
        &MeshLimits::default(),
        Default::default(),
    )
    .unwrap();
    let o = view(256, 256);
    let mut reference = StreamingRenderer::new(&scene, &o, Some(&prep.textures)).unwrap();
    let _ = prep
        .try_stream_pages(None, |p| {
            reference.render_pages(&p).unwrap();
            std::ops::ControlFlow::<()>::Continue(())
        })
        .unwrap();
    let expected = reference.finish().unwrap();
    let actual = StreamingRenderer::pull_prepared(&o, &prep, None).unwrap().0;
    for (a, b) in actual
        .rgba
        .as_chunks::<4>()
        .0
        .iter()
        .zip(expected.rgba.as_chunks::<4>().0)
    {
        assert_eq!(a, b);
    }
}

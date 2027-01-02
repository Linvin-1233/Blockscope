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
fn covered_displays_do_not_repeat_sample_tests() {
    let (_dir, m) = glass_pack(88);
    let tests = |n| {
        measure(displays(3, n, false), &view(48, 48), Some(&m));
        WORK.get()[2]
    };
    let one = tests(1);
    let many = tests(192);
    assert!(one > 0 && many <= 2 * one, "{one} -> {many}");
}

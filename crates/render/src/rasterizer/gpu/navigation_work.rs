use super::*;
use blockscope_material::AssetSource;
use blockscope_nbt::{NbtCompound, NbtValue};
use blockscope_scene::{BlockEntity, Entity};

#[path = "../../../tests/support/mod.rs"]
mod support;

#[test]
fn one_addition_increases_ray_work_by_at_most_half() {
    let pack = tempfile::tempdir().unwrap();
    support::pack(pack.path());
    let states = pack.path().join("assets/minecraft/blockstates");
    std::fs::copy(
        states.join("stone.json"),
        states.join("blue_stained_glass.json"),
    )
    .unwrap();
    let mut source = AssetSource::new();
    source.add_dir(pack.path()).unwrap();
    let materials = MaterialSet::open(source).unwrap();
    let display = |name: &str, local_pos, yaw| {
        let mut state = NbtCompound::default();
        state.insert("Name".into(), NbtValue::String(name.into()));
        let mut data = NbtCompound::default();
        data.insert("block_state".into(), NbtValue::Compound(state));
        Entity {
            id: "minecraft:block_display".into(),
            local_pos,
            rotation: [yaw, 0.],
            motion: None,
            data,
        }
    };
    let mut cells = vec![0; 32 * 16 * 4];
    let palette = [
        "minecraft:air",
        "minecraft:stone",
        "minecraft:water",
        "minecraft:blue_stained_glass",
        "minecraft:oak_sign",
    ];
    let mut previous = None;
    for step in 0..=6 {
        match step {
            1..=3 => cells[step] = step as u32,
            6 => cells[6] = 4,
            _ => {}
        }
        let mut region = support::region("wall", [0; 3], [32, 16, 4], &palette, &cells);
        for x in 0..32 {
            for y in 0..16 {
                region
                    .entities
                    .push(display("minecraft:stone", [x as f64, y as f64, 2.], 0.));
            }
        }
        if step >= 4 {
            region.entities.push(display(palette[3], [4., 0., 0.], 37.));
        }
        if step >= 5 {
            region.entities.push(Entity {
                id: "minecraft:armor_stand".into(),
                local_pos: [5., 0., 0.],
                rotation: [0.; 2],
                motion: None,
                data: Default::default(),
            });
        }
        if step == 6 {
            let mut data = NbtCompound::default();
            data.insert("Text1".into(), NbtValue::String("A".into()));
            region.block_entities.push(BlockEntity {
                local_pos: [6, 0, 0],
                id: "minecraft:sign".into(),
                data,
            });
        }
        let world = support::scene(vec![region]);
        let nav = NavigationScene::new(&world, &materials, MeshLimits::default()).unwrap();
        let view = RenderOptions {
            width: 128,
            height: 96,
            supersample: 1,
            sphere_fit: true,
            render_bounds: Some(nav.rotation_bounds()),
            ..Default::default()
        };
        let mut session = match nav.open(&view) {
            Ok(s) => s,
            Err(e) if e.code == crate::RenderErrorCode::BackendUnavailable => return,
            Err(e) => panic!("{e}"),
        };
        let work = session
            .render_frame_no_readback(&view)
            .unwrap()
            .pixels_tested;
        eprintln!("step {step}: {work}");
        assert!(work > 0);
        if let Some(last) = previous {
            assert!(work * 2 <= last * 3, "step {step}: {last} -> {work}");
        }
        previous = Some(work);
    }
}

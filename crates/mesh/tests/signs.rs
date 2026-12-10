use blockscope_mesh::{BlockCatalog, ColorBlockCatalog};
use blockscope_scene::BlockStateKey;
use std::collections::BTreeMap;

fn bounds(name: &str, property: &str, value: &str) -> ([f32; 3], [f32; 3], usize) {
    let state = BlockStateKey::new(name, BTreeMap::from([(property.into(), value.into())]));
    let model = ColorBlockCatalog::default().resolve(&state).model;
    let mut min = [f32::INFINITY; 3];
    let mut max = [f32::NEG_INFINITY; 3];
    for q in &model.quads {
        for p in q.vertices {
            for a in 0..3 {
                min[a] = min[a].min(p[a]);
                max[a] = max[a].max(p[a]);
            }
        }
    }
    (min, max, model.quads.len())
}

#[test]
fn standing_sign_has_horizontal_board_and_post_and_respects_rotation() {
    let (min, max, count) = bounds("minecraft:oak_sign", "rotation", "0");
    assert_eq!(count, 12);
    assert!((max[0] - min[0] - 16.0).abs() < 0.001);
    assert!((max[2] - min[2] - 4.0 / 3.0).abs() < 0.001);
    assert!(min[1].abs() < 0.001);
    assert!((max[1] - 52.0 / 3.0).abs() < 0.001);
    let (min, max, _) = bounds("minecraft:oak_sign", "rotation", "4");
    assert!((max[2] - min[2] - 16.0).abs() < 0.001);
    assert!((max[0] - min[0] - 4.0 / 3.0).abs() < 0.001);
}

#[test]
fn wall_sign_has_no_post_and_sits_on_its_supporting_face() {
    let (min, max, count) = bounds("minecraft:oak_wall_sign", "facing", "east");
    assert_eq!(count, 6);
    assert!((min[0] - 1.0 / 3.0).abs() < 0.001);
    assert!((max[0] - 5.0 / 3.0).abs() < 0.001);
    assert!((min[1] - 13.0 / 3.0).abs() < 0.001);
    assert!((max[1] - 37.0 / 3.0).abs() < 0.001);
    assert!((max[2] - min[2] - 16.0).abs() < 0.001);
}

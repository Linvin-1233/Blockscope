use blockscope_entity::{EntityCatalog, ModelFamily, ModelPart};
use std::path::Path;

fn family(file: &str, id: &str) -> ModelFamily {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("data/models/misc")
        .join(format!("{file}.json"));
    let json = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    let catalog =
        EntityCatalog::from_json(include_str!("../data/versions.json"), &[], &[&json]).unwrap();
    catalog
        .families()
        .find(|family| family.id == id)
        .unwrap_or_else(|| panic!("missing family {id}"))
        .clone()
}

fn part<'a>(parts: &'a [ModelPart], name: &str) -> &'a ModelPart {
    fn find<'a>(parts: &'a [ModelPart], name: &str) -> Option<&'a ModelPart> {
        for part in parts {
            if part.name == name {
                return Some(part);
            }
            if let Some(found) = find(&part.children, name) {
                return Some(found);
            }
        }
        None
    }
    find(parts, name).unwrap_or_else(|| panic!("missing part {name}"))
}

fn box_count(parts: &[ModelPart]) -> usize {
    parts
        .iter()
        .map(|part| part.boxes.len() + box_count(&part.children))
        .sum()
}

fn close(actual: [f32; 3], expected: [f32; 3]) {
    for axis in 0..3 {
        assert!(
            (actual[axis] - expected[axis]).abs() < 1e-4,
            "{actual:?} != {expected:?}"
        );
    }
}

#[test]
fn boat_hull_retains_baked_geometry_paddles_and_renderer_orientation() {
    let family = family("boats", "boat");
    assert_eq!(family.texture_size, [128, 64]);
    assert_eq!(family.source_version, "26.2");
    assert!(!family.reviewed);
    assert_eq!(box_count(&family.parts), 9);
    close(part(&family.parts, "root").rotation, [0.0, -90.0, 0.0]);
    assert_eq!(part(&family.parts, "root").scale, [-1.0, 1.0, 1.0]);
    let left = part(&family.parts, "left");
    assert_eq!(left.pivot, [0.0, 2.0, 9.0]);
    assert_eq!(left.boxes[0].from, [-14.0, 3.0, 8.0]);
    assert_eq!(left.boxes[0].to, [14.0, 9.0, 10.0]);
    assert_eq!(left.boxes[0].uv, [0.0, 43.0]);
    let paddle = part(&family.parts, "right_paddle");
    close(paddle.rotation, [0.0, 180.0, -11.25]);
    close(paddle.boxes[1].from, [3.001, 8.0, -1.0]);
    assert!(
        !family
            .all_part_names()
            .iter()
            .any(|name| name.contains("water"))
    );
}

#[test]
fn bamboo_raft_is_not_a_boat_hull_alias() {
    let family = family("boats", "raft");
    assert_eq!(family.texture_size, [128, 64]);
    assert_eq!(box_count(&family.parts), 6);
    let bottom = part(&family.parts, "bottom");
    assert_eq!(bottom.boxes.len(), 2);
    close(bottom.pivot, [0.0, 8.1, 1.0]);
    close(bottom.boxes[0].from, [-14.0, -0.9, -3.0]);
    close(bottom.boxes[0].to, [14.0, 19.1, 1.0]);
    assert_eq!(part(&family.parts, "left_paddle").boxes[0].uv, [0.0, 24.0]);
    assert!(!family.all_part_names().contains(&"left"));
    assert!(
        !family
            .all_part_names()
            .iter()
            .any(|name| name.contains("water"))
    );
}

#[test]
fn chest_boat_and_raft_include_the_actual_closed_chest_mesh() {
    for (id, boxes, chest_y) in [("chest_boat", 12, 11.0), ("chest_raft", 9, 16.1)] {
        let family = family("boats", id);
        assert_eq!(family.texture_size, [128, 128]);
        assert_eq!(family.source_version, "26.2");
        assert!(!family.reviewed);
        assert_eq!(box_count(&family.parts), boxes);
        let bottom = part(&family.parts, "chest_bottom");
        close(bottom.pivot, [-2.0, chest_y, -6.0]);
        close(bottom.boxes[0].from, [-2.0, chest_y - 8.0, -6.0]);
        close(bottom.boxes[0].to, [10.0, chest_y, 6.0]);
        assert_eq!(bottom.boxes[0].uv, [0.0, 76.0]);
        close(bottom.rotation, [0.0, -90.0, 0.0]);
        assert_eq!(part(&family.parts, "chest_lid").boxes[0].uv, [0.0, 59.0]);
        assert_eq!(part(&family.parts, "chest_lock").boxes.len(), 1);
    }
}

#[test]
fn minecart_frame_retains_all_five_baked_panels() {
    let family = family("minecarts", "minecart");
    assert_eq!(family.texture_size, [64, 32]);
    assert_eq!(family.source_version, "26.2");
    assert!(!family.reviewed);
    assert_eq!(box_count(&family.parts), 5);
    close(part(&family.parts, "root").rotation, [0.0, 0.0, 0.0]);
    assert_eq!(part(&family.parts, "root").scale, [-1.0, 1.0, 1.0]);
    let left = part(&family.parts, "left");
    assert_eq!(left.pivot, [0.0, 2.0, -7.0]);
    assert_eq!(left.boxes[0].from, [-8.0, 3.0, -8.0]);
    assert_eq!(left.boxes[0].to, [8.0, 11.0, -6.0]);
    assert_eq!(part(&family.parts, "bottom").boxes[0].uv, [0.0, 10.0]);
    assert_eq!(
        part(&family.parts, "bottom").boxes[0].from,
        [-10.0, -6.0, -1.0]
    );
    assert_eq!(part(&family.parts, "bottom").boxes[0].to, [10.0, 10.0, 1.0]);
    assert!(!family.all_part_names().contains(&"contents"));
}

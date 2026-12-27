use super::translate_part;
use crate::ModelPart;

pub(super) fn applies(base: &str, data_version: i32) -> bool {
    matches!(base, "ZOMBIE" | "HUSK" | "DROWNED")
        && matches!(data_version, 3578..=3955 | 4080..=4556 | 4671)
}

pub(super) fn historical_part(
    root: &mut ModelPart,
    baby: bool,
    data_version: i32,
    drowned_outer_slot: bool,
) {
    if baby {
        for part in &mut root.children {
            let is_head = part.name == "head";
            let scale = if is_head { 0.75 } else { 0.5 };
            let delta = std::array::from_fn(|axis| {
                let pivot = part.pivot[axis] - root.pivot[axis];
                pivot * (scale - 1.0) - if axis == 1 { 12.0 } else { 0.0 }
            });
            translate_part(part, delta);
            part.scale = part.scale.map(|axis| axis * scale);
            if is_head && data_version < 4080 {
                // AgeableListModel rendered the hat in the body group.
                for hat in &mut part.children {
                    if hat.name == "hat" {
                        hat.scale = hat.scale.map(|axis| axis * (0.5 / 0.75));
                    }
                }
            }
        }
    }

    // Until per-slot armor was introduced in 1.21.9, Drowned used a 0.5
    // deformation for both humanoid layers. The shared adult meshes use
    // the 1.0 outer-layer deformation.
    if drowned_outer_slot && data_version < 4554 {
        shrink_outer_layer(root);
    }
}

fn shrink_outer_layer(part: &mut ModelPart) {
    for cube in &mut part.boxes {
        cube.inflate -= 0.5;
    }
    for child in &mut part.children {
        shrink_outer_layer(child);
    }
}

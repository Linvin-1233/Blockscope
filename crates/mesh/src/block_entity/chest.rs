use super::primitive::{Matrix, add_cube, cube, transform};
use super::{BlockEntityGeometry, prop, single, yaw};
use crate::FaceDirection;
use blockscope_scene::BlockStateKey;

pub(super) fn chest(state: &BlockStateKey, name: &str) -> Option<BlockEntityGeometry> {
    let base = match name {
        "chest" => "normal",
        "trapped_chest" => "trapped",
        "ender_chest" => "ender",
        "copper_chest" | "waxed_copper_chest" => "copper",
        "exposed_copper_chest" | "waxed_exposed_copper_chest" => "copper_exposed",
        "weathered_copper_chest" | "waxed_weathered_copper_chest" => "copper_weathered",
        "oxidized_copper_chest" | "waxed_oxidized_copper_chest" => "copper_oxidized",
        _ => return None,
    };
    let kind = if name == "ender_chest" {
        "single"
    } else {
        prop(state, "type").unwrap_or("single")
    };
    let kind = match kind {
        "left" | "right" => kind,
        _ => "single",
    };
    let suffix = if kind == "single" {
        String::new()
    } else {
        format!("_{kind}")
    };
    let mut geometry = single(&format!("entity/chest/{base}{suffix}"), false);
    // These are the existing material chest's closed body, lid and latch,
    // shared with color-only fallback rather than a second chest renderer.
    let (x1, x2) = match kind {
        "left" => (0.0, 15.0),
        "right" => (1.0, 16.0),
        _ => (1.0, 15.0),
    };
    for (from, to, uv) in [
        ([x1, 0.0, 1.0], [x2, 10.0, 15.0], [0.0, 19.0]),
        ([x1, 9.0, 1.0], [x2, 14.0, 15.0], [0.0, 0.0]),
    ] {
        chest_box(&mut geometry, from, to, uv);
    }
    let (x, width) = match kind {
        "left" => (0.0, 1.0),
        "right" => (15.0, 1.0),
        _ => (7.0, 2.0),
    };
    chest_box(
        &mut geometry,
        [x, 7.0, 15.0],
        [x + width, 11.0, 16.0],
        [0.0, 0.0],
    );
    // The existing chest atlas has its front at +Z, unlike most block models.
    let angle = -yaw(state);
    transform(
        &mut geometry.model,
        Matrix::translate([-8.0; 3])
            .then(Matrix::rotate([0.0, angle, 0.0]))
            .then(Matrix::translate([8.0; 3])),
    );
    geometry.model.ambient_occlusion = true;
    Some(geometry)
}

fn chest_box(geometry: &mut BlockEntityGeometry, from: [f32; 3], to: [f32; 3], origin: [f32; 2]) {
    let start = geometry.model.quads.len();
    add_cube(
        &mut geometry.model,
        cube(from, to, origin),
        [64.0, 64.0],
        0,
        Matrix::IDENTITY,
    );
    let [u, v] = origin;
    let [w, h, d]: [f32; 3] = std::array::from_fn(|a| to[a] - from[a]);
    // Preserve the original material provider's corner order and UV contract.
    for q in &mut geometry.model.quads[start..] {
        q.uv = match q.face {
            FaceDirection::Down => [
                [u + d, v],
                [u + d, v + d],
                [u + d + w, v + d],
                [u + d + w, v],
            ],
            FaceDirection::Up => [
                [u + d + w, v + d],
                [u + d + w, v],
                [u + d + w + w, v],
                [u + d + w + w, v + d],
            ],
            FaceDirection::North => [
                [u + d, v + d],
                [u + d, v + d + h],
                [u + d + w, v + d + h],
                [u + d + w, v + d],
            ],
            FaceDirection::South => [
                [u + d + w + d, v + d],
                [u + d + w + d, v + d + h],
                [u + d + w + d + w, v + d + h],
                [u + d + w + d + w, v + d],
            ],
            FaceDirection::West => [
                [u, v + d],
                [u, v + d + h],
                [u + d, v + d + h],
                [u + d, v + d],
            ],
            FaceDirection::East => [
                [u + d + w, v + d],
                [u + d + w, v + d + h],
                [u + d + w + d, v + d + h],
                [u + d + w + d, v + d],
            ],
        }
        .map(|uv| uv.map(|v| v / 64.0));
    }
}

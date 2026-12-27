use super::primitive::{self, Matrix, add_cube, cube, parts, resting};
use super::{BlockEntityGeometry, around_center, data, prop, rotation, single, texture, yaw};
use crate::Rgba;
use blockscope_scene::BlockStateKey;

pub(super) fn banner(state: &BlockStateKey, wall: bool, color: Rgba) -> BlockEntityGeometry {
    let mut geometry = single("entity/banner_base", false);
    geometry.textures.push(texture("entity/banner/base", color));
    let angle = if wall { -yaw(state) } else { -rotation(state) };
    let root = Matrix::translate([0.0, -24.0, 0.0])
        .then(Matrix::scale([2.0 / 3.0, 2.0 / 3.0, -2.0 / 3.0]))
        .then(Matrix::rotate([0.0, angle, 0.0]))
        .then(Matrix::translate([8.0, 0.0, 8.0]));
    parts(
        &mut geometry.model,
        if wall {
            data::WALL_BANNER
        } else {
            data::BANNER
        },
        [64.0, 64.0],
        0,
        root,
        &resting,
    );
    parts(
        &mut geometry.model,
        if wall {
            data::WALL_BANNER_FLAG
        } else {
            data::BANNER_FLAG
        },
        [64.0, 64.0],
        1,
        root,
        &|part| {
            let mut rotation = part.rotation;
            // BannerFlagModel at phase zero: (-.0125 + .01*cos(0))*PI.
            rotation[0] = 0.45;
            (rotation, [0.0; 3])
        },
    );
    for quad in &mut geometry.model.quads {
        quad.tint = geometry.textures[quad.texture as usize].tint;
    }
    geometry
}

pub(super) fn pot(state: &BlockStateKey) -> BlockEntityGeometry {
    let mut geometry = single("entity/decorated_pot/decorated_pot_base", false);
    let root = Matrix::scale([1.0, -1.0, 1.0])
        .then(Matrix::translate([0.0, 24.0, 0.0]))
        .then(around_center(180.0 - yaw(state)));
    parts(
        &mut geometry.model,
        data::POT_BASE,
        [32.0, 32.0],
        0,
        root,
        &resting,
    );
    // Slot order follows saved sherd order: back, left, right, front.
    for name in ["back", "left", "right", "front"] {
        let slot = geometry.textures.len() as u16;
        geometry.textures.push(texture(
            "entity/decorated_pot/decorated_pot_side",
            Rgba::WHITE,
        ));
        for part in data::POT_SIDES.iter().filter(|part| part.name == name) {
            // Vanilla explicitly requests only Direction.NORTH for each side.
            primitive::parts_with_faces(
                &mut geometry.model,
                std::slice::from_ref(part),
                [16.0, 16.0],
                slot,
                root,
                &resting,
                &[crate::FaceDirection::North],
            );
        }
    }
    geometry
}

pub(super) fn beacon() -> BlockEntityGeometry {
    let mut geometry = single("block/glass", false);
    geometry
        .textures
        .push(texture("block/obsidian", Rgba::WHITE));
    geometry.textures.push(texture("block/beacon", Rgba::WHITE));
    for (from, to, slot) in [
        ([0.0, 0.0, 0.0], [16.0, 16.0, 16.0], 0),
        ([2.0, 0.1, 2.0], [14.0, 3.0, 14.0], 1),
        ([3.0, 3.0, 3.0], [13.0, 14.0, 13.0], 2),
    ] {
        let start = geometry.model.quads.len();
        add_cube(
            &mut geometry.model,
            cube(from, to, [0.0; 2]),
            [16.0; 2],
            slot,
            Matrix::IDENTITY,
        );
        for q in &mut geometry.model.quads[start..] {
            q.uv = crate::face_uv(q.face, q.vertices);
            if slot == 1 && q.normal[1] == 0.0 {
                for (p, uv) in q.vertices.iter().zip(&mut q.uv) {
                    uv[1] = (13.0 + (3.0 - p[1]) / 2.9 * 3.0) / 16.0;
                }
            }
            if slot == 0 {
                q.layer = Some(crate::RenderLayer::Cutout);
            }
        }
    }
    geometry
}

pub(super) fn statue(state: &BlockStateKey, name: &str) -> BlockEntityGeometry {
    let oxidation = name.strip_prefix("waxed_").unwrap_or(name);
    let suffix = if oxidation.starts_with("exposed_") {
        "_exposed"
    } else if oxidation.starts_with("weathered_") {
        "_weathered"
    } else if oxidation.starts_with("oxidized_") {
        "_oxidized"
    } else {
        ""
    };
    let layer = match prop(state, "copper_golem_pose").unwrap_or("standing") {
        "running" => data::STATUE_RUNNING,
        "sitting" => data::STATUE_SITTING,
        "star" => data::STATUE_STAR,
        _ => data::STATUE,
    };
    // Standing's baked root is already translated to Y=24. The other statue
    // layers have an origin-zero root; setupAnim sets its Z rotation to PI.
    let y = if layer.first().is_some_and(|p| p.name == "__jar_root__") {
        0.0
    } else {
        -24.0
    };
    let root = Matrix::translate([0.0, y, 0.0])
        .then(Matrix::scale([-1.0, 1.0, 1.0]))
        .then(Matrix::rotate([0.0, 180.0 - yaw(state), 0.0]))
        .then(Matrix::translate([8.0, 0.0, 8.0]));
    let mut geometry = single(&format!("entity/copper_golem/copper_golem{suffix}"), false);
    parts(&mut geometry.model, layer, [64.0, 64.0], 0, root, &resting);
    geometry
}

pub(super) fn book(state: &BlockStateKey, lectern: bool) -> BlockEntityGeometry {
    let mut geometry = single("entity/enchanting_table_book", true);
    let openness: f32 = if lectern { 1.5 } else { 0.0 };
    let root = Matrix::translate([0.0, -24.0, 0.0])
        .then(Matrix::scale([1.0, -1.0, 1.0]))
        .then(Matrix::translate([
            0.0,
            if lectern { -2.0 } else { 0.0 },
            0.0,
        ]))
        .then(Matrix::rotate([
            0.0,
            0.0,
            if lectern { 67.5 } else { 80.0 },
        ]))
        .then(Matrix::rotate([
            0.0,
            if lectern { -yaw(state) } else { 0.0 },
            0.0,
        ]))
        .then(Matrix::translate([
            8.0,
            if lectern { 17.0 } else { 13.6 },
            8.0,
        ]));
    parts(
        &mut geometry.model,
        data::BOOK,
        [64.0, 32.0],
        0,
        root,
        &|part| {
            let mut rotation = part.rotation;
            let mut offset = [0.0; 3];
            rotation[1] = match part.name {
                "left_lid" => 180.0 + openness.to_degrees(),
                "right_lid" | "right_pages" => -openness.to_degrees(),
                "left_pages" => openness.to_degrees(),
                "flip_page1" => (openness * (1.0 - 2.0 * 0.1)).to_degrees(),
                "flip_page2" => (openness * (1.0 - 2.0 * 0.9)).to_degrees(),
                _ => rotation[1],
            };
            if matches!(
                part.name,
                "left_pages" | "right_pages" | "flip_page1" | "flip_page2"
            ) {
                offset[0] = openness.sin();
            }
            (rotation, offset)
        },
    );
    geometry
}

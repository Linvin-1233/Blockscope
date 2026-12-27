mod support;

use blockscope_mesh::{BlockCatalog, ColorBlockCatalog, FaceDirection, block_entity_geometry};
use blockscope_scene::BlockStateKey;

struct TypedCatalog(ColorBlockCatalog);

impl BlockCatalog for TypedCatalog {
    fn resolve(&self, state: &BlockStateKey) -> blockscope_mesh::ResolvedBlock {
        let Some(mut geometry) = block_entity_geometry(state) else {
            return self.0.resolve(state);
        };
        for q in &mut geometry.model.quads {
            q.texture += 7;
        }
        blockscope_mesh::ResolvedBlock {
            color: blockscope_mesh::Rgba::WHITE,
            layer: blockscope_mesh::RenderLayer::Opaque,
            model: std::sync::Arc::new(geometry.model),
            known: true,
        }
    }
}

fn state(name: &str, props: &[(&str, &str)]) -> BlockStateKey {
    let mut state = BlockStateKey::simple(format!("minecraft:{name}"));
    for (key, value) in props {
        state.properties.insert((*key).into(), (*value).into());
    }
    state
}

fn bounds(model: &blockscope_mesh::BlockModel) -> ([f32; 3], [f32; 3]) {
    let mut min = [f32::INFINITY; 3];
    let mut max = [f32::NEG_INFINITY; 3];
    for point in model.quads.iter().flat_map(|q| q.vertices) {
        for axis in 0..3 {
            min[axis] = min[axis].min(point[axis]);
            max[axis] = max[axis].max(point[axis]);
        }
    }
    (min, max)
}

#[test]
fn closed_shulker_has_full_shell_and_six_directional_atlas_bases() {
    for facing in ["up", "down", "north", "south", "west", "east"] {
        let geometry = block_entity_geometry(&state("shulker_box", &[("facing", facing)])).unwrap();
        let (min, max) = bounds(&geometry.model);
        for axis in 0..3 {
            assert!((min[axis] - 0.004).abs() < 0.0001, "{facing} {min:?}");
            assert!((max[axis] - 15.996).abs() < 0.0001, "{facing} {max:?}");
        }
        assert!(!geometry.model.is_full_cube);
        assert_eq!(geometry.textures[0].path, "entity/shulker/shulker");
        assert!(
            geometry
                .model
                .quads
                .iter()
                .all(|q| q.texture == 0 && q.cullface.is_none())
        );
    }
    let model = block_entity_geometry(&state("red_shulker_box", &[]))
        .unwrap()
        .model;
    let lid = model
        .quads
        .iter()
        .find(|q| q.normal == FaceDirection::Up.normal() && q.vertices[0][1] > 15.99)
        .unwrap();
    assert!(lid.uv.iter().all(|uv| uv[1] >= 0.0 && uv[1] <= 0.25));
}

#[test]
fn shulker_lid_orientation_preserves_vanilla_direction_uv_roll() {
    for (facing, normal, first) in [
        ("up", [0.0, 1.0, 0.0], [15.996, 15.996, 15.996]),
        ("down", [0.0, -1.0, 0.0], [15.996, 0.004, 0.004]),
        ("north", [0.0, 0.0, -1.0], [0.004, 0.004, 0.004]),
        ("south", [0.0, 0.0, 1.0], [15.996, 0.004, 15.996]),
        ("west", [-1.0, 0.0, 0.0], [0.004, 0.004, 15.996]),
        ("east", [1.0, 0.0, 0.0], [15.996, 0.004, 0.004]),
    ] {
        let geometry = block_entity_geometry(&state("shulker_box", &[("facing", facing)])).unwrap();
        let lid = &geometry.model.quads[7];
        for axis in 0..3 {
            assert!(
                (lid.normal[axis] - normal[axis]).abs() < 0.0001,
                "{facing}: {lid:?}"
            );
            assert!(
                (lid.vertices[0][axis] - first[axis]).abs() < 0.0001,
                "{facing}: {lid:?}"
            );
        }
        assert_eq!(lid.uv[0], [32.0 / 64.0, 16.0 / 64.0]);
    }
}

#[test]
fn each_bed_half_owns_only_its_two_outer_legs() {
    for (part, leg_z) in [("head", 0.0), ("foot", 13.0)] {
        let geometry =
            block_entity_geometry(&state("blue_bed", &[("part", part), ("facing", "north")]))
                .unwrap();
        let model = &geometry.model;
        let (min, max) = bounds(model);
        assert_eq!(min, [0.0, 0.0, 0.0]);
        assert_eq!(max, [16.0, 9.0, 16.0]);
        for p in model
            .quads
            .iter()
            .flat_map(|q| q.vertices)
            .filter(|p| p[1] == 0.0)
        {
            assert!(p[2] == leg_z || p[2] == leg_z + 3.0, "{part}: {p:?}");
        }
        assert!(!model.is_full_cube);
        assert_eq!(geometry.textures[0].path, "entity/bed/blue");
    }
    let east =
        block_entity_geometry(&state("blue_bed", &[("part", "head"), ("facing", "east")])).unwrap();
    assert!(
        east.model
            .quads
            .iter()
            .flat_map(|q| q.vertices)
            .filter(|p| p[1] == 0.0)
            .all(|p| p[0] >= 13.0)
    );
}

#[test]
fn typed_fallback_retains_non_cube_geometry_without_assets_or_nbt() {
    let catalog = ColorBlockCatalog::new().unwrap();
    for name in [
        "red_bed",
        "shulker_box",
        "skeleton_skull",
        "dragon_head",
        "piglin_head",
        "white_banner",
        "decorated_pot",
        "conduit",
        "beacon",
        "copper_golem_statue",
        "oak_hanging_sign",
    ] {
        let block = catalog.resolve(&state(name, &[]));
        assert!(!block.model.quads.is_empty(), "{name}");
        assert!(!block.model.is_full_cube, "{name}");
    }
}

#[test]
fn skull_mounts_use_saved_rotation_and_wall_attachment_origin() {
    let north =
        block_entity_geometry(&state("skeleton_wall_skull", &[("facing", "north")])).unwrap();
    assert_eq!(bounds(&north.model), ([4.0, 4.0, 8.0], [12.0, 12.0, 16.0]));
    let east = block_entity_geometry(&state("skeleton_wall_skull", &[("facing", "east")])).unwrap();
    assert_eq!(bounds(&east.model), ([0.0, 4.0, 4.0], [8.0, 12.0, 12.0]));
    let ground = block_entity_geometry(&state("skeleton_skull", &[("rotation", "4")])).unwrap();
    let front = &ground.model.quads[2];
    assert_eq!(front.normal, [1.0, 0.0, 0.0]);
    assert!(front.vertices.iter().all(|p| p[0] == 12.0));
    assert_eq!(
        front
            .uv
            .iter()
            .map(|uv| uv[1])
            .fold(f32::INFINITY, f32::min),
        8.0 / 32.0
    );
    assert_eq!(
        front
            .uv
            .iter()
            .map(|uv| uv[1])
            .fold(f32::NEG_INFINITY, f32::max),
        16.0 / 32.0
    );
}

#[test]
fn dragon_mirrored_horn_swaps_side_atlas_faces_not_only_u_corners() {
    let geometry = block_entity_geometry(&state("dragon_head", &[("rotation", "0")])).unwrap();
    let west = geometry
        .model
        .quads
        .iter()
        .find(|q| {
            q.normal == [-1.0, 0.0, 0.0] && q.vertices.iter().all(|p| p[0] == 10.25 && p[1] > 10.0)
        })
        .unwrap();
    let min = west.uv.iter().map(|uv| uv[0]).fold(f32::INFINITY, f32::min);
    let max = west
        .uv
        .iter()
        .map(|uv| uv[0])
        .fold(f32::NEG_INFINITY, f32::max);
    assert_eq!((min, max), (0.0, 6.0 / 256.0));
}

#[test]
fn pots_keep_neck_and_four_independently_addressable_sherd_surfaces() {
    let geometry = block_entity_geometry(&state("decorated_pot", &[("facing", "north")])).unwrap();
    let (min, max) = bounds(&geometry.model);
    assert_eq!(min, [1.0, 0.0, 1.0]);
    assert_eq!(max, [15.0, 19.9, 15.0]);
    for (slot, axis, plane) in [(1, 2, 1.0), (2, 0, 1.0), (3, 0, 15.0), (4, 2, 15.0)] {
        let faces: Vec<_> = geometry
            .model
            .quads
            .iter()
            .filter(|q| q.texture == slot)
            .collect();
        assert_eq!(faces.len(), 1);
        assert!(
            faces
                .iter()
                .flat_map(|q| q.vertices)
                .all(|p| p[axis] == plane)
        );
        assert!(
            faces
                .iter()
                .flat_map(|q| q.uv)
                .all(|uv| uv[0] >= 1.0 / 16.0 && uv[0] <= 15.0 / 16.0)
        );
    }
}

#[test]
fn static_books_are_append_only_and_lectern_requires_saved_block_state() {
    assert!(block_entity_geometry(&state("lectern", &[("has_book", "false")])).is_none());
    let lectern = block_entity_geometry(&state(
        "lectern",
        &[("has_book", "true"), ("facing", "north")],
    ))
    .unwrap();
    assert!(lectern.append);
    assert!(
        lectern
            .model
            .quads
            .iter()
            .flat_map(|q| q.vertices)
            .all(|p| p[1] > 12.0)
    );
    let enchanting = block_entity_geometry(&state("enchanting_table", &[])).unwrap();
    assert!(enchanting.append);
    assert!(
        enchanting
            .model
            .quads
            .iter()
            .flat_map(|q| q.vertices)
            .all(|p| p[1] > 12.0)
    );
}

#[test]
fn moving_piston_without_saved_renderer_data_has_no_invented_cube() {
    let block = ColorBlockCatalog::default().resolve(&state("moving_piston", &[]));
    assert!(block.model.quads.is_empty());
    assert!(!block.model.is_full_cube);
}

#[test]
fn block_entity_geometry_rejects_foreign_namespaces_and_unregistered_families() {
    assert!(block_entity_geometry(&BlockStateKey::simple("mod:red_bed")).is_none());
    assert!(block_entity_geometry(&state("imaginary_shulker_box", &[])).is_none());
    assert!(block_entity_geometry(&state("imaginary_head", &[])).is_none());
}

#[test]
fn isolated_half_bed_retains_exact_final_positions_uvs_and_texture_at_negative_page_edge() {
    let bed = state("red_bed", &[("part", "head"), ("facing", "north")]);
    let scene = support::scene(vec![support::region_states(
        "head_only",
        [-65, 3, 64],
        [1, 1, 1],
        &[bed],
        &[0],
    )]);
    let mesh = blockscope_mesh::build_mesh(
        &scene,
        &TypedCatalog(ColorBlockCatalog::default()),
        &Default::default(),
    )
    .unwrap();
    let (page, top) = mesh
        .pages
        .iter()
        .flat_map(|page| page.quads.iter().map(move |q| (page, q)))
        .find(|(page, q)| {
            page.quad_normal(q) == [0.0, 1.0, 0.0]
                && page
                    .quad_positions(q)
                    .iter()
                    .all(|p| p[1] + page.origin[1] as f32 == 3.5625)
        })
        .unwrap();
    let positions = page
        .quad_positions(top)
        .map(|p| std::array::from_fn::<_, 3, _>(|a| p[a] + page.origin[a] as f32));
    assert!(positions.iter().all(|p| p[0] == -65.0 || p[0] == -64.0));
    assert!(positions.iter().all(|p| p[2] == 64.0 || p[2] == 65.0));
    assert_eq!(top.texture, 7);
    for uv in top.uvs.map(blockscope_mesh::decode_uv) {
        assert!(uv[0] == 6.0 / 64.0 || uv[0] == 22.0 / 64.0);
        assert!(uv[1] == 6.0 / 64.0 || uv[1] == 22.0 / 64.0);
    }
    assert!(
        mesh.pages
            .iter()
            .flat_map(|p| &p.quads)
            .flat_map(|q| q.uvs)
            .all(|uv| uv[0] >= 0)
    );
}

#[test]
fn partial_block_entity_never_culls_its_full_cube_neighbors_face() {
    let bed = state("red_bed", &[("part", "foot"), ("facing", "north")]);
    let stone = state("stone", &[]);
    let scene = support::scene(vec![support::region_states(
        "touching",
        [0, 0, 0],
        [2, 1, 1],
        &[bed, stone],
        &[0, 1],
    )]);
    let mesh = blockscope_mesh::build_mesh(
        &scene,
        &TypedCatalog(ColorBlockCatalog::default()),
        &Default::default(),
    )
    .unwrap();
    assert!(mesh.pages.iter().any(|page| page.quads.iter().any(|q| {
        page.quad_normal(q) == [-1.0, 0.0, 0.0]
            && q.texture == blockscope_mesh::NO_TEXTURE
            && page.quad_positions(q).iter().all(|p| p[0] == 1.0)
    })));
}

#[test]
fn all_typed_quads_keep_outward_winding_and_valid_texture_slots() {
    for name in [
        "red_bed",
        "shulker_box",
        "skeleton_skull",
        "dragon_head",
        "piglin_head",
        "player_head",
        "white_banner",
        "white_wall_banner",
        "decorated_pot",
        "conduit",
        "bell",
        "copper_golem_statue",
        "enchanting_table",
    ] {
        let geometry = block_entity_geometry(&state(name, &[])).unwrap();
        for q in &geometry.model.quads {
            let a = std::array::from_fn::<_, 3, _>(|i| q.vertices[1][i] - q.vertices[0][i]);
            let b = std::array::from_fn::<_, 3, _>(|i| q.vertices[2][i] - q.vertices[0][i]);
            let cross = [
                a[1] * b[2] - a[2] * b[1],
                a[2] * b[0] - a[0] * b[2],
                a[0] * b[1] - a[1] * b[0],
            ];
            let dot: f32 = (0..3).map(|i| cross[i] * q.normal[i]).sum();
            assert!(dot > 0.0, "{name}: {q:?}");
            assert!((q.texture as usize) < geometry.textures.len(), "{name}");
            assert!(q.cullface.is_none(), "{name}");
        }
    }
}

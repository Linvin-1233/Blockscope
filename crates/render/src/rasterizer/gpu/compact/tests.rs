use super::{
    CompactQuad, FaceShades, PACK_CUTOUT, PACK_SHADE_OFF, corner_positions, corner_uvs, face_group,
    face_normal, layout, qualify, shade,
};
use crate::{LightingProfile, RenderOptions};
use blockscope_mesh::FaceDirection;
use blockscope_mesh::{BillboardMode, MeshPage, Quad, QuadPositions, RenderLayer, Vertex};

/// The shaders select these flags with their own constants. A
/// mismatch is invisible in a render test when nothing sits behind
/// the quad: a fragment written with alpha 0 looks the same as a
/// discarded one. So the constants are compared directly.
///
/// The cutout flag was bit 0 in both shaders while the record packs
/// it in bit 3, which is inside the face-group code. That made the
/// alpha test depend on the face: it never ran on -X/-Y/-Z, so a
/// tree's holes wrote depth and hid whatever was behind them.
#[test]
fn shader_flag_constants_match_the_record_packing() {
    for (name, shader) in [
        ("compact.wgsl", include_str!("../shaders/compact.wgsl")),
        ("instanced.wgsl", include_str!("../shaders/instanced.wgsl")),
    ] {
        for (constant, packed) in [
            ("FLAG_CUTOUT", PACK_CUTOUT),
            ("PACK_SHADE_OFF", PACK_SHADE_OFF),
        ] {
            let bit = packed.trailing_zeros();
            let expected = format!("const {constant}: u32 = 1u << {bit}u;");
            assert!(
                shader.contains(&expected),
                "{name} must declare `{expected}` to match the record packing; \
                 the record holds {constant} in bit {bit}"
            );
        }
    }
}

fn face_page(origin: [i32; 3], normal: [f32; 3], positions: [[f32; 3]; 4]) -> MeshPage {
    let mut float_positions = Vec::new();
    let mut float_normals = Vec::new();
    let uvs = [[0, 0], [4096, 0], [4096, 4096], [0, 4096]];
    let quad = Quad::new(
        std::array::from_fn(|index| Vertex {
            position: positions[index],
            uv: uvs[index],
        }),
        normal,
        [10, 20, 30, 255],
        [3, 2, 1, 0],
        7,
        RenderLayer::Cutout,
        true,
        &mut float_positions,
        &mut float_normals,
    );
    MeshPage {
        origin,
        quads: vec![quad],
        float_positions,
        float_normals,
        instances: Vec::new(),
    }
}

/// Emit one face exactly as `blockscope-mesh` does: corners follow the
/// face group's layout and UVs follow `face_uv` for that direction.
fn mesh_face(origin: [i32; 3], group: usize, min: [f32; 3], extent: [f32; 2]) -> MeshPage {
    let layout = super::corner_layout(group);
    let normal_axis = match group {
        0 | 1 => 0,
        2 | 3 => 1,
        _ => 2,
    };
    let mut positions = [[0f32; 3]; 4];
    for (corner, (on_u, on_v)) in layout.signs.iter().enumerate() {
        positions[corner][normal_axis] = min[normal_axis];
        positions[corner][layout.u_axis] = min[layout.u_axis] + if *on_u { extent[0] } else { 0.0 };
        positions[corner][layout.v_axis] = min[layout.v_axis] + if *on_v { extent[1] } else { 0.0 };
    }
    // UVs come from the same face_uv derivation the mesh uses, scaled to
    // Q12 like the mesh does.
    let direction = match group {
        0 => FaceDirection::West,
        1 => FaceDirection::East,
        2 => FaceDirection::Down,
        3 => FaceDirection::Up,
        4 => FaceDirection::North,
        _ => FaceDirection::South,
    };
    let uv_float = blockscope_mesh::face_uv(
        direction,
        positions.map(|position| position.map(|value| value * 16.0)),
    );
    let uvs = uv_float.map(blockscope_mesh::encode_uv);
    let mut float_positions = Vec::new();
    let mut float_normals = Vec::new();
    let mut normal = [0.0f32; 3];
    normal[normal_axis] = if group.is_multiple_of(2) { -1.0 } else { 1.0 };
    let quad = Quad::new(
        std::array::from_fn(|index| Vertex {
            position: positions[index],
            uv: uvs[index],
        }),
        normal,
        [10, 20, 30, 255],
        [3, 2, 1, 0],
        7,
        RenderLayer::Cutout,
        true,
        &mut float_positions,
        &mut float_normals,
    );
    MeshPage {
        origin,
        quads: vec![quad],
        float_positions,
        float_normals,
        instances: Vec::new(),
    }
}

fn south_face(origin: [i32; 3]) -> MeshPage {
    mesh_face(origin, 5, [0.0, 0.0, 1.0], [1.0, 1.0])
}

#[test]
fn compact_record_is_32_bytes_without_padding() {
    assert_eq!(std::mem::size_of::<CompactQuad>(), 32);
    // All fields are at most 2-byte aligned, so the record itself is too.
    // wgpu only needs the stride to be a multiple of 4.
    let align = std::mem::align_of::<CompactQuad>();
    assert!(
        32u32.is_multiple_of(align as u32),
        "size must be a multiple of alignment"
    );
    assert!(32u32.is_multiple_of(4));
}

#[test]
fn compact_layout_offsets_match_the_record() {
    let layout = layout();
    assert_eq!(layout.array_stride, 32);
    assert_eq!(layout.step_mode, wgpu::VertexStepMode::Instance);
    let offsets: Vec<u64> = layout.attributes.iter().map(|attr| attr.offset).collect();
    assert_eq!(offsets, vec![0, 8, 16, 20, 24, 28, 30]);
}

#[test]
fn qualify_accepts_an_axis_aligned_grid_face() {
    let page = south_face([0, 0, 0]);
    let options = RenderOptions::default();
    let record = qualify(&page, &page.quads[0], [0, 0, 0], &options).expect("unit face qualifies");
    assert_eq!(face_group(record), 5);
    assert_eq!(record.origin, [0, 0, 16, 0]);
    assert_eq!(record.size, [16, 16]);
    assert_eq!(record.texture, 7);
    assert_eq!(record.color, [10, 20, 30, 255]);
    assert_eq!(record.ao, [3, 2, 1, 0]);
    assert!(record.is_cutout());
    assert!(!record.is_translucent());
    assert!(!record.shade_off());
}

#[test]
fn qualify_rejects_off_grid_positions() {
    let page = face_page(
        [0, 0, 0],
        [0.0, 0.0, 1.0],
        [
            [0.0, 0.0, 1.0],
            [0.5, 0.0, 1.0],
            [0.5, 0.3, 1.0],
            [0.0, 0.3, 1.0],
        ],
    );
    assert!(matches!(page.quads[0].positions, QuadPositions::Float(_)));
    let options = RenderOptions::default();
    assert!(qualify(&page, &page.quads[0], [0, 0, 0], &options).is_none());
}

#[test]
fn qualify_rejects_float_normals() {
    let page = face_page(
        [0, 0, 0],
        [0.0, 0.6, 0.8],
        [
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [1.0, 1.0, 0.0],
            [0.0, 1.0, 0.0],
        ],
    );
    assert_eq!(page.quad_normal(&page.quads[0]), [0.0, 0.6, 0.8]);
    let options = RenderOptions::default();
    assert!(qualify(&page, &page.quads[0], [0, 0, 0], &options).is_none());
}

#[test]
fn qualify_rejects_billboards() {
    let mut page = south_face([0, 0, 0]);
    page.quads[0] = page.quads[0]
        .clone()
        .with_billboard(BillboardMode::Vertical);
    let options = RenderOptions::default();
    assert!(qualify(&page, &page.quads[0], [0, 0, 0], &options).is_none());
}

#[test]
fn qualify_rejects_non_planar_quads() {
    // The normal is axis-aligned but the corners are not on one plane
    // along that axis, so no (origin, size) pair reconstructs it.
    let page = face_page(
        [0, 0, 0],
        [0.0, 0.0, 1.0],
        [
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 1.0],
            [1.0, 1.0, 1.0],
            [0.0, 1.0, 0.0],
        ],
    );
    let options = RenderOptions::default();
    assert!(qualify(&page, &page.quads[0], [0, 0, 0], &options).is_none());
}

#[test]
fn qualify_rejects_non_rectangular_quads() {
    // Planar along Z, but the four corners do not form a rectangle.
    let page = face_page(
        [0, 0, 0],
        [0.0, 0.0, 1.0],
        [
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [1.0, 0.5, 0.0],
            [0.0, 1.0, 0.0],
        ],
    );
    let options = RenderOptions::default();
    assert!(qualify(&page, &page.quads[0], [0, 0, 0], &options).is_none());
}

#[test]
fn qualify_rejects_origins_that_overflow_i16() {
    // The record stores region-local 1/16 units in i16, so a page more
    // than 2047 blocks from the region origin cannot be encoded. The
    // region builder must pass a region origin that keeps pages local.
    let page = south_face([2048, 0, 0]);
    let options = RenderOptions::default();
    assert!(qualify(&page, &page.quads[0], [0, 0, 0], &options).is_none());
    // The same page qualifies once the region origin is next to it.
    assert!(qualify(&page, &page.quads[0], [2048, 0, 0], &options).is_some());
}

#[test]
fn qualify_accepts_a_page_in_the_same_region_with_region_local_origin() {
    let page = south_face([16, 16, 16]);
    let options = RenderOptions::default();
    let record = qualify(&page, &page.quads[0], [0, 0, 0], &options).expect("qualifies");
    // Page origin 16 blocks = 256 sixteenths, plus the face offset 16.
    assert_eq!(record.origin, [256, 256, 272, 0]);
}

#[test]
fn qualify_rejects_uvs_that_are_not_a_rectangle() {
    let mut page = south_face([0, 0, 0]);
    page.quads[0].uvs = [[0, 0], [4096, 0], [4096, 4096], [100, 4096]];
    let options = RenderOptions::default();
    assert!(qualify(&page, &page.quads[0], [0, 0, 0], &options).is_none());
}

#[test]
fn corner_positions_round_trip_matches_page_positions() {
    let page = south_face([5, 7, 3]);
    let options = RenderOptions::default();
    let record = qualify(&page, &page.quads[0], [0, 0, 0], &options).expect("qualifies");
    let reconstructed = corner_positions(record, [5, 7, 3]);
    assert_eq!(reconstructed, page.quad_positions(&page.quads[0]));
}

#[test]
fn corner_positions_match_for_every_face_group() {
    // Asymmetric min and extent per axis, so a swapped tangent axis or a
    // flipped sign shows up as a position mismatch.
    let mins: [[f32; 3]; 6] = [
        [1.0, 2.0, 3.0],
        [1.0, 2.0, 3.0],
        [3.0, 1.0, 2.0],
        [3.0, 1.0, 2.0],
        [2.0, 3.0, 1.0],
        [2.0, 3.0, 1.0],
    ];
    let options = RenderOptions::default();
    for (group, min) in mins.into_iter().enumerate() {
        let page = mesh_face([0, 0, 0], group, min, [1.0, 2.0]);
        let record = qualify(&page, &page.quads[0], [0, 0, 0], &options)
            .unwrap_or_else(|| panic!("group {group} should qualify"));
        assert_eq!(face_group(record), group, "group {group}");
        assert_eq!(
            corner_positions(record, [0, 0, 0]),
            page.quad_positions(&page.quads[0]),
            "group {group}"
        );
        assert_eq!(corner_uvs(record), page.quads[0].uvs(), "group {group}");
    }
}

#[test]
fn uv_rect_decodes_to_the_original_uvs() {
    let page = south_face([0, 0, 0]);
    let options = RenderOptions::default();
    let record = qualify(&page, &page.quads[0], [0, 0, 0], &options).expect("qualifies");
    assert_eq!(corner_uvs(record), page.quads[0].uvs());
}

#[test]
fn face_group_of_a_record_matches_the_face_group_rule() {
    // One unit face per axis through the mesh emitter helper, so the
    // normal sign maps to the same face group the full record path uses.
    for (group, normal) in [
        (0usize, [-1.0, 0.0, 0.0]),
        (1, [1.0, 0.0, 0.0]),
        (2, [0.0, -1.0, 0.0]),
        (3, [0.0, 1.0, 0.0]),
        (4, [0.0, 0.0, -1.0]),
        (5, [0.0, 0.0, 1.0]),
    ] {
        let page = mesh_face([0, 0, 0], group, [0.0; 3], [1.0, 1.0]);
        assert_eq!(page.quad_normal(&page.quads[0]), normal, "group {group}");
        let options = RenderOptions::default();
        let record = qualify(&page, &page.quads[0], [0, 0, 0], &options)
            .unwrap_or_else(|| panic!("group {group} should qualify"));
        assert_eq!(face_group(record), group, "group {group}");
        assert_eq!(face_normal(group), normal, "group {group}");
    }
}

#[test]
fn shade_follows_lighting_profile_and_quad_shade_flag() {
    let mut page = south_face([0, 0, 0]);
    let options = RenderOptions {
        lighting: LightingProfile::SimpleAoV1,
        ..Default::default()
    };
    let record = qualify(&page, &page.quads[0], [0, 0, 0], &options).unwrap();
    let expected = options.lighting.face_shade([0.0, 0.0, 1.0]);
    assert!((shade(record, options.lighting) - expected).abs() < 1e-6);

    page.quads[0].shade = false;
    let record = qualify(&page, &page.quads[0], [0, 0, 0], &options).unwrap();
    assert_eq!(shade(record, options.lighting), 1.0);

    let flat = RenderOptions {
        lighting: LightingProfile::FlatV1,
        ..Default::default()
    };
    page.quads[0].shade = true;
    let record = qualify(&page, &page.quads[0], [0, 0, 0], &flat).unwrap();
    assert_eq!(shade(record, flat.lighting), 1.0);
    assert_eq!(record.ao, [3, 3, 3, 3]);
}

#[test]
fn translucent_layer_is_flagged() {
    let mut page = south_face([0, 0, 0]);
    page.quads[0].layer = RenderLayer::Translucent;
    let options = RenderOptions::default();
    let record = qualify(&page, &page.quads[0], [0, 0, 0], &options).unwrap();
    assert!(record.is_translucent());
    assert!(!record.is_cutout());
}

#[test]
fn opaque_layer_sets_no_layer_flags() {
    let mut page = south_face([0, 0, 0]);
    page.quads[0].layer = RenderLayer::Opaque;
    let options = RenderOptions::default();
    let record = qualify(&page, &page.quads[0], [0, 0, 0], &options).unwrap();
    assert!(!record.is_translucent());
    assert!(!record.is_cutout());
}

#[test]
fn face_shades_match_the_lighting_profile_per_group() {
    let shades = FaceShades::new(LightingProfile::SimpleAoV1);
    assert_eq!(std::mem::size_of::<FaceShades>(), 96);
    for (group, shade) in shades.shades.iter().enumerate() {
        let expected = LightingProfile::SimpleAoV1.face_shade(face_normal(group));
        assert_eq!(shade[0], expected, "group {group}");
    }
    let flat = FaceShades::new(LightingProfile::FlatV1);
    assert!(flat.shades.iter().all(|shade| shade[0] == 1.0));
}

#[test]
fn fluid_surface_quads_do_not_qualify_but_full_cube_translucent_quads_do() {
    use blockscope_mesh::{ColorBlockCatalog, Mesh, MeshLimits, build_mesh};
    use blockscope_scene::{BlockStateKey, PackedIndices, Region, Scene, SceneMetadata};
    let build = |palette: Vec<BlockStateKey>, cells: &[u32]| -> Mesh {
        let states =
            PackedIndices::from_values(PackedIndices::bits_for_palette(palette.len()), cells)
                .unwrap();
        let region = Region {
            name: "main".to_string(),
            origin: [0, 0, 0],
            size: [2, 2, 2],
            data_version: 3700,
            palette,
            states,
            block_entities: Vec::new(),
            entities: Vec::new(),
            pending_block_tick_count: 0,
            pending_fluid_tick_count: 0,
        };
        let scene = Scene::new(
            SceneMetadata {
                litematic_version: 7,
                minecraft_data_version: 3700,
                ..Default::default()
            },
            vec![region],
            Vec::new(),
        )
        .unwrap();
        build_mesh(
            &scene,
            &ColorBlockCatalog::default(),
            &MeshLimits::default(),
        )
        .unwrap()
    };
    let options = RenderOptions::default();
    let count = |mesh: &Mesh| -> (usize, usize) {
        let mut accepted = 0;
        let mut rejected = 0;
        for page in &mesh.pages {
            for quad in &page.quads {
                if quad.layer != RenderLayer::Translucent {
                    continue;
                }
                if qualify(page, quad, [0, 0, 0], &options).is_some() {
                    accepted += 1;
                } else {
                    rejected += 1;
                }
            }
        }
        (accepted, rejected)
    };

    // Ice and glass are translucent full cubes on the 1/16 grid, so every
    // quad takes the compact record.
    let cubes = build(
        ["minecraft:air", "minecraft:ice", "minecraft:glass"]
            .iter()
            .map(|name| BlockStateKey::simple(*name))
            .collect(),
        &[1, 1, 1, 1, 2, 2, 2, 2],
    );
    assert_eq!(count(&cubes), (32, 0));

    // Water is never on the grid: a resting source surface sits at 8/9 of
    // a block and flowing water slopes between corner heights, so the mesh
    // emits float-position quads. These go to the fallback as full records
    // and the translucent session must still draw them there.
    let water = build(
        ["minecraft:air", "minecraft:stone", "minecraft:water"]
            .iter()
            .map(|name| BlockStateKey::simple(*name))
            .collect(),
        &[1, 1, 1, 1, 2, 2, 2, 2],
    );
    let (accepted, rejected) = count(&water);
    assert_eq!(accepted, 0);
    assert!(rejected > 0);
}

#[test]
fn every_opaque_and_cutout_block_quad_in_a_real_mesh_qualifies() {
    // A real mesh mixes stone, leaves (cutout), and water (translucent).
    // All block faces are axis-aligned on the 1/16 grid, so every
    // opaque/cutout quad must take the compact record.
    use blockscope_mesh::{ColorBlockCatalog, MeshLimits, build_mesh};
    use blockscope_scene::{BlockStateKey, PackedIndices, Region, Scene, SceneMetadata};
    let palette: Vec<BlockStateKey> = [
        "minecraft:air",
        "minecraft:stone",
        "minecraft:oak_leaves",
        "minecraft:water",
    ]
    .iter()
    .map(|name| BlockStateKey::simple(*name))
    .collect();
    let states = PackedIndices::from_values(
        PackedIndices::bits_for_palette(palette.len()),
        &[1, 2, 3, 1, 2, 3, 1, 2],
    )
    .unwrap();
    let region = Region {
        name: "main".to_string(),
        origin: [0, 0, 0],
        size: [2, 2, 2],
        data_version: 3700,
        palette,
        states,
        block_entities: Vec::new(),
        entities: Vec::new(),
        pending_block_tick_count: 0,
        pending_fluid_tick_count: 0,
    };
    let scene = Scene::new(
        SceneMetadata {
            litematic_version: 7,
            minecraft_data_version: 3700,
            ..Default::default()
        },
        vec![region],
        Vec::new(),
    )
    .unwrap();
    let mesh = build_mesh(
        &scene,
        &ColorBlockCatalog::default(),
        &MeshLimits::default(),
    )
    .unwrap();
    eprintln!(
        "stats: opaque={} cutout={} translucent={} pages={}",
        mesh.statistics.opaque_quads,
        mesh.statistics.cutout_quads,
        mesh.statistics.translucent_quads,
        mesh.pages.len()
    );
    for page in &mesh.pages {
        eprintln!("page origin={:?} quads={}", page.origin, page.quads.len());
    }
    let options = RenderOptions::default();
    let mut rejected = Vec::new();
    let mut accepted = 0;
    for page in &mesh.pages {
        for quad in &page.quads {
            if quad.layer == RenderLayer::Translucent {
                continue;
            }
            match qualify(page, quad, [0, 0, 0], &options) {
                Some(_) => accepted += 1,
                None => rejected.push(format!(
                    "layer={:?} positions={:?} normal={:?} corners={:?} uv0={:?} uv2={:?}",
                    quad.layer,
                    std::mem::discriminant(&quad.positions),
                    page.quad_normal(quad),
                    page.quad_positions(quad),
                    quad.uvs()[0],
                    quad.uvs()[2],
                )),
            }
        }
    }
    assert!(!rejected.is_empty() || accepted > 0, "no quads found");
    assert!(
        rejected.is_empty(),
        "rejected {} quads:\n{}",
        rejected.len(),
        rejected.join("\n")
    );
}

use super::*;

const AIR: u32 = 0;
const STONE: u32 = 1;
const GLASS: u32 = 2;

fn palette() -> Vec<BlockStateKey> {
    vec![
        BlockStateKey::simple("minecraft:air"),
        BlockStateKey::simple("minecraft:stone"),
        BlockStateKey::simple("minecraft:glass"),
    ]
}

/// One region spanning `pages` pages per axis; `fill` returns the palette
/// id for each block by local position.
fn cube(pages: i32, fill: impl Fn([i64; 3]) -> u32) -> Scene {
    let size = i64::from(pages) * i64::from(PAGE);
    let mut values = Vec::with_capacity((size * size * size) as usize);
    for y in 0..size {
        for z in 0..size {
            for x in 0..size {
                values.push(fill([x, y, z]));
            }
        }
    }
    let region = blockscope_scene::Region {
        name: "cube".to_string(),
        origin: [0, 0, 0],
        size: [size as u32; 3],
        data_version: 3700,
        palette: palette(),
        states: blockscope_scene::PackedIndices::from_values(2, &values).unwrap(),
        block_entities: Vec::new(),
        entities: Vec::new(),
        pending_block_tick_count: 0,
        pending_fluid_tick_count: 0,
    };
    Scene::new(Default::default(), vec![region], Vec::new()).unwrap()
}

fn always(_: [i32; 3]) -> bool {
    true
}

fn graph(scene: &Scene) -> PageGraph {
    PageGraph::new(scene, opaque_full_cube_predicate())
}

/// Entry pages for a camera looking from the -x,+y,+z corner.
fn entries(graph: &PageGraph) -> Vec<[i32; 3]> {
    graph.entry_pages([1.0, -1.0, -1.0], &always)
}

#[test]
fn solid_cube_reaches_only_its_surface_pages() {
    let scene = cube(3, |_| STONE);
    let graph = graph(&scene);
    assert_eq!(graph.len(), 27);
    let visible = graph.visible_pages(&entries(&graph), &always);
    assert_eq!(visible.len(), 26, "interior page must be occluded");
    assert!(!visible.contains(&[1, 1, 1]));
    assert!(visible.contains(&[0, 0, 0]));
    assert!(visible.contains(&[2, 2, 2]));
}

#[test]
fn solid_cube_from_a_camera_page_outside_the_scene() {
    let scene = cube(3, |_| STONE);
    let graph = graph(&scene);
    // The camera page is air one page west of the cube.
    let visible = graph.visible_pages(&[[-1, 1, 1]], &always);
    assert_eq!(visible.len(), 26);
    assert!(!visible.contains(&[1, 1, 1]));
}

#[test]
fn hollow_shell_reaches_interior_through_an_opening() {
    // A 3x3x3-page stone cube with the centre page hollowed out except
    // for a single block, reached through a one-block tunnel from the
    // west face along x at the centre row.
    let centre = i64::from(PAGE) + 8;
    let fill = |[x, y, z]: [i64; 3]| -> u32 {
        let in_centre_page = (x / 16 == 1) && (y / 16 == 1) && (z / 16 == 1);
        let in_tunnel = y == centre && z == centre && x < i64::from(PAGE);
        if in_tunnel {
            return AIR;
        }
        if in_centre_page {
            // One block in the middle of the hollow page.
            return if x == 24 && y == 24 && z == 24 {
                STONE
            } else {
                AIR
            };
        }
        STONE
    };
    let scene = cube(3, fill);
    let graph = graph(&scene);
    assert!(graph.is_occupied([1, 1, 1]));
    assert!(!graph.is_solid([0, 1, 1]), "the tunnel page must be open");
    let visible = graph.visible_pages(&entries(&graph), &always);
    assert!(
        visible.contains(&[1, 1, 1]),
        "the hollow page is visible through the tunnel"
    );
    assert_eq!(visible.len(), 27);
}

#[test]
fn sealed_shell_hides_its_interior() {
    let fill = |[x, y, z]: [i64; 3]| -> u32 {
        let in_centre_page = (x / 16 == 1) && (y / 16 == 1) && (z / 16 == 1);
        if in_centre_page {
            if x == 24 && y == 24 && z == 24 {
                STONE
            } else {
                AIR
            }
        } else {
            STONE
        }
    };
    let scene = cube(3, fill);
    let graph = graph(&scene);
    let visible = graph.visible_pages(&entries(&graph), &always);
    assert!(!visible.contains(&[1, 1, 1]));
    assert_eq!(visible.len(), 26);
}

#[test]
fn a_page_with_air_is_not_a_wall() {
    // A 16x16x16 page of stone with one air block on its west face must
    // not be treated as solid: a ray can pass through the gap.
    let fill = |[x, y, z]: [i64; 3]| -> u32 {
        if x == 0 && y == 0 && z == 0 {
            AIR
        } else {
            STONE
        }
    };
    let scene = cube(1, fill);
    let graph = graph(&scene);
    assert!(graph.is_occupied([0, 0, 0]));
    assert!(!graph.is_solid([0, 0, 0]));
}

#[test]
fn glass_pages_are_open_and_the_page_behind_is_visible() {
    // glass | stone: the stone page is seen through the glass.
    let size = i64::from(PAGE);
    let mut values = Vec::new();
    for _y in 0..size {
        for _z in 0..size {
            for x in 0..2 * size {
                values.push(if x < size { GLASS } else { STONE });
            }
        }
    }
    let region = blockscope_scene::Region {
        name: "wall".to_string(),
        origin: [0, 0, 0],
        size: [2 * PAGE as u32, PAGE as u32, PAGE as u32],
        data_version: 3700,
        palette: palette(),
        states: blockscope_scene::PackedIndices::from_values(2, &values).unwrap(),
        block_entities: Vec::new(),
        entities: Vec::new(),
        pending_block_tick_count: 0,
        pending_fluid_tick_count: 0,
    };
    let scene = Scene::new(Default::default(), vec![region], Vec::new()).unwrap();
    let graph = graph(&scene);
    assert!(graph.is_solid([1, 0, 0]), "stone page is solid");
    assert!(!graph.is_solid([0, 0, 0]), "glass page is open");
    let visible = graph.visible_pages(&[[-1, 0, 0]], &always);
    assert!(visible.contains(&[1, 0, 0]));
}

#[test]
fn isolated_page_reaches_itself() {
    let scene = cube(1, |_| STONE);
    let graph = graph(&scene);
    let visible = graph.visible_pages(&[[-1, 0, 0]], &always);
    assert_eq!(visible, BTreeSet::from([[0, 0, 0]]));
}

#[test]
fn frustum_filter_excludes_far_pages_before_the_search() {
    let scene = cube(3, |_| STONE);
    let graph = graph(&scene);
    // The east column of pages is off screen.
    let frustum = |page: [i32; 3]| page[0] < 2;
    assert_eq!(graph.frustum_pages(&frustum).len(), 18);
    let visible = graph.visible_pages(&entries(&graph), &frustum);
    assert_eq!(visible.len(), 17, "the interior page stays occluded");
    assert!(visible.iter().all(|page| page[0] < 2));
    // Without the filter every surface page is reached.
    assert_eq!(graph.visible_pages(&entries(&graph), &always).len(), 26);
}

#[test]
fn a_filter_that_removes_air_on_the_path_also_removes_what_it_shields() {
    // The frustum predicate must be an intersects-viewport test: every
    // page a visible ray passes through contains a point projecting into
    // the viewport. A stricter filter can cut the air the search travels
    // through, which is what this test pins down.
    let scene = cube(3, |_| STONE);
    let graph = graph(&scene);
    let visible = graph.visible_pages(&entries(&graph), &|page: [i32; 3]| page[0] == 0);
    assert_eq!(visible.len(), 8);
    assert!(visible.iter().all(|page| page[0] == 0));
}

#[test]
fn region_extends_one_page_past_the_scene() {
    let scene = cube(3, |_| STONE);
    let graph = graph(&scene);
    assert_eq!(graph.min, [-1, -1, -1]);
    assert_eq!(graph.max, [3, 3, 3]);
}

#[test]
fn entry_pages_are_the_faces_the_camera_looks_into() {
    let scene = cube(1, |_| STONE);
    let graph = graph(&scene);
    // Looking toward +x: every entry page sits on the low x face.
    let entries = graph.entry_pages([1.0, 0.0, 0.0], &always);
    assert!(!entries.is_empty());
    assert!(entries.iter().all(|page| page[0] == -1));
    assert_eq!(entries.len(), 3 * 3);
    // Looking down: a ray enters through the top face.
    let entries = graph.entry_pages([0.0, -1.0, 0.0], &always);
    assert!(entries.iter().all(|page| page[1] == 1));
    // Looking up: through the bottom face.
    let entries = graph.entry_pages([0.0, 1.0, 0.0], &always);
    assert!(entries.iter().all(|page| page[1] == -1));
}

#[test]
fn page_coordinates_follow_block_coordinates_across_zero() {
    assert_eq!(page_of([0, 15, -1]), [0, 0, -1]);
    assert_eq!(page_of([-16, 16, 31]), [-1, 1, 1]);
    let bounds = page_bounds([-1, 0, 2]);
    assert_eq!(bounds.min, [-16, 0, 32]);
    assert_eq!(bounds.max_exclusive, [0, 16, 48]);
}

#[test]
fn a_region_starting_mid_page_maps_blocks_to_the_right_pages() {
    // A 1x1x1 stone block at world x=17 lies in page [1,0,0].
    let region = blockscope_scene::Region {
        name: "offset".to_string(),
        origin: [17, 0, 0],
        size: [1, 1, 1],
        data_version: 3700,
        palette: palette(),
        states: blockscope_scene::PackedIndices::from_values(2, &[STONE]).unwrap(),
        block_entities: Vec::new(),
        entities: Vec::new(),
        pending_block_tick_count: 0,
        pending_fluid_tick_count: 0,
    };
    let scene = Scene::new(Default::default(), vec![region], Vec::new()).unwrap();
    let graph = graph(&scene);
    assert!(graph.is_occupied([1, 0, 0]));
    let sampled = PageGraph::from_drawable(&scene, &graph.closed.keys().copied().collect());
    assert_eq!(sampled.closed, graph.closed);
    assert_eq!(
        graph.closed_mask([1, 0, 0]),
        0,
        "one stone cannot seal a page face"
    );
    assert_eq!(graph.len(), 1);
}

#[test]
fn visible_from_adds_an_occupied_camera_page_as_a_root() {
    // The camera sits inside the cube's centre page. Without that root
    // the search starts on the region boundary and the centre page stays
    // hidden behind the shell; with it, the page the camera is in is
    // reachable and so is every page it borders.
    let scene = cube(3, |_| STONE);
    let graph = graph(&scene);
    let visible = visible_from(&graph, [1.0, -1.0, -1.0], Some([1, 1, 1]), &always);
    assert!(visible.contains(&[1, 1, 1]));
    assert_eq!(visible.len(), 27);
}

#[test]
fn visible_from_ignores_an_air_camera_page() {
    // The camera page is air one page west of the cube: nothing to add,
    // so the interior page stays occluded exactly as before.
    let scene = cube(3, |_| STONE);
    let graph = graph(&scene);
    let visible = visible_from(&graph, [1.0, -1.0, -1.0], Some([-1, 1, 1]), &always);
    assert!(!visible.contains(&[1, 1, 1]));
    assert_eq!(visible.len(), 26);
}

#[test]
fn visible_from_without_a_camera_page_matches_entry_pages_alone() {
    let scene = cube(3, |_| STONE);
    let graph = graph(&scene);
    let entries = entries(&graph);
    let expected = graph.visible_pages(&entries, &always);
    let visible = visible_from(&graph, [1.0, -1.0, -1.0], None, &always);
    assert_eq!(visible, expected);
}

#[test]
fn page_cull_on_an_auto_fit_camera_keeps_every_frustum_page() {
    let scene = cube(3, |_| STONE);
    let graph = graph(&scene);
    let drawable = graph.frustum_pages(&always);
    let camera = crate::Camera::new(&scene.bounds, &crate::RenderOptions::default()).unwrap();
    let cull = page_cull(
        &graph,
        &camera,
        [40.0, 40.0, 40.0],
        &scene.bounds,
        true,
        &drawable,
        &always,
    );
    assert_eq!(cull.visible, drawable);
    assert_eq!(cull.total, 27);
    assert!(!cull.is_occluded([1, 1, 1]));
}

#[test]
fn page_cull_never_occludes_a_page_the_graph_does_not_know() {
    // Entity pages are not in the graph. They pass the frustum, so they
    // must stay visible whatever the search reaches.
    let scene = cube(3, |_| STONE);
    let graph = graph(&scene);
    let mut drawable = graph.frustum_pages(&always);
    drawable.insert([5, 5, 5]);
    let camera = crate::Camera::new(&scene.bounds, &crate::RenderOptions::default()).unwrap();
    let cull = page_cull(
        &graph,
        &camera,
        [40.0, 40.0, 40.0],
        &scene.bounds,
        false,
        &drawable,
        &always,
    );
    assert!(!cull.is_occluded([5, 5, 5]));
    assert!(cull.is_occluded([1, 1, 1]));
    assert_eq!(cull.total, 28);
}

#[test]
fn page_cull_culls_only_the_interior_of_a_shell_with_an_air_gap() {
    // stone shell | air page | stone slab. The slab is visible through
    // the gap. A viewport predicate that only admits drawable pages
    // would refuse to travel through the air page and hide the slab.
    let fill = |[x, _y, _z]: [i64; 3]| -> u32 { if (16..32).contains(&x) { AIR } else { STONE } };
    let scene = cube(3, fill);
    let graph = graph(&scene);
    let camera = crate::Camera::new(&scene.bounds, &crate::RenderOptions::default()).unwrap();
    // Only the drawable pages are "in the frustum" for the set-based
    // predicate; the geometric one admits every page.
    let drawable: BTreeSet<[i32; 3]> = graph
        .closed
        .keys()
        .copied()
        .filter(|page| always(*page))
        .collect();
    let set_only = |page: [i32; 3]| drawable.contains(&page);
    let cull = page_cull(
        &graph,
        &camera,
        [40.0, 40.0, 40.0],
        &scene.bounds,
        false,
        &drawable,
        &set_only,
    );
    let geometric = page_cull(
        &graph,
        &camera,
        [40.0, 40.0, 40.0],
        &scene.bounds,
        false,
        &drawable,
        &always,
    );
    // Looking toward +x from the west: the east slab is reached through
    // the gap only when the search may travel through the air page.
    assert!(
        geometric.visible.contains(&[2, 1, 1]),
        "geometric predicate reaches the far slab"
    );
    assert!(
        !cull.visible.contains(&[2, 1, 1]),
        "set-membership predicate cannot cross the air gap"
    );
}

/// Diagnostic, opt-in through `BLOCKSCOPE_CULL_SCENE=<litematic>`: how
/// many occlusion-graph cells close on every face at each cell size.
/// The production graph is 16^3 pages; this also tries 8, 4, and 2 so
/// a scene can be read as "would a finer graph help" before anyone
/// builds one. Measured 2026-12-03 on `四边形大宗`, a redstone machine:
/// 0% walls at 16, 8, and 4; 7% at 2. That scene has no opaque faces
/// to speak of, so page-level occlusion is correctly inert on it and a
/// finer graph would not change that.
#[test]
fn finer_cells_close_faces_on_a_real_build() {
    let Ok(path) = std::env::var("BLOCKSCOPE_CULL_SCENE") else {
        eprintln!("skipping: BLOCKSCOPE_CULL_SCENE not set");
        return;
    };
    let input = std::fs::read(&path).unwrap();
    let decode = blockscope_core::DecodeLimits {
        max_input_bytes: 1 << 36,
        max_decompressed_bytes: 1 << 36,
        max_total_bytes: 1 << 36,
        ignore_block_entity_nbt: true,
        ..Default::default()
    };
    let scene_limits = blockscope_core::LitematicLimits {
        max_volume_per_region: 1 << 36,
        max_total_volume: 1 << 36,
        max_regions: 4096,
        ..Default::default()
    };
    let file = blockscope_core::LitematicFile::parse_bytes(&input, &decode, &scene_limits).unwrap();
    let scene = file.into_scene().unwrap();
    let predicate = opaque_full_cube_predicate();
    for cell in [16i64, 8, 4, 2] {
        let (occupied, walls) = cell_summary(&scene, &predicate, cell);
        eprintln!(
            "cell {cell}: occupied {occupied}, walls {walls} ({:.0}%)",
            100.0 * walls as f64 / occupied.max(1) as f64
        );
    }
}

/// Occupied cells and how many are opaque full cubes on every face, at
/// an arbitrary cell size. Mirrors `collect_region` with `cell` for
/// `PAGE`; an air block opens every face of its cell.
fn cell_summary(
    scene: &Scene,
    is_opaque: &dyn Fn(&BlockStateKey) -> bool,
    cell: i64,
) -> (usize, usize) {
    let mut closed: BTreeMap<[i32; 3], u8> = BTreeMap::new();
    for region in &scene.regions {
        let mut flags = Vec::with_capacity(region.palette.len());
        for state in &region.palette {
            let non_air = !state.is_air();
            let opaque = non_air && is_opaque(state);
            flags.push(u8::from(non_air) | (u8::from(opaque) << 1));
        }
        let [sx, sy, sz] = region.size;
        let origin = region.origin;
        let cell_of = |world: i64, axis: usize| -> (i32, u8) {
            let index = (world.div_euclid(cell)) as i32;
            let in_cell = world.rem_euclid(cell);
            let mut bits = 0u8;
            if in_cell == 0 {
                bits |= 1 << (axis * 2);
            }
            if in_cell == cell - 1 {
                bits |= 1 << (axis * 2 + 1);
            }
            (index, bits)
        };
        let mut values = region.states.iter();
        for y in origin[1]..origin[1] + sy as i64 {
            for z in origin[2]..origin[2] + sz as i64 {
                for x in origin[0]..origin[0] + sx as i64 {
                    let Some(value) = values.next() else { break };
                    let Some(flag) = flags.get(value as usize) else {
                        continue;
                    };
                    let (cx, fx) = cell_of(x, 0);
                    let (cy, fy) = cell_of(y, 1);
                    let (cz, fz) = cell_of(z, 2);
                    let entry = closed.entry([cx, cy, cz]).or_insert(ALL_CLOSED);
                    if flag & NON_AIR == 0 {
                        *entry = 0;
                    } else if flag & OPAQUE == 0 {
                        *entry &= !(fx | fy | fz);
                    }
                }
            }
        }
    }
    let occupied = closed.len();
    let walls = closed.values().filter(|mask| **mask == ALL_CLOSED).count();
    (occupied, walls)
}

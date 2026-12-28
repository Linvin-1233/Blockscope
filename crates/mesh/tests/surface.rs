mod support;
use blockscope_mesh::{
    ColorBlockCatalog, MeshLimits, SurfaceCatalog, build_mesh, region_palette_id,
};
use support::{region, scene};

#[test]
fn portal_and_gateway_faces_follow_their_distinct_neighbor_rules() {
    let r = region(
        "portal-surfaces",
        [0; 3],
        [5, 2, 1],
        &[
            "minecraft:air",
            "minecraft:end_portal",
            "minecraft:end_gateway",
            "minecraft:stone",
            "minecraft:oak_slab",
            "example:unknown",
        ],
        &[1, 2, 2, 2, 2, 3, 3, 0, 4, 5],
    );
    let scene = scene(vec![r]);
    let catalog = ColorBlockCatalog::default();
    let surfaces = SurfaceCatalog::new(&scene, &catalog);
    let mut scratch = surfaces.scratch().unwrap();
    let mut faces = |p| {
        scratch
            .faces(&surfaces, p, |p| {
                region_palette_id(&scene.regions[0], p.map(i64::from)).map(|id| [0, id])
            })
            .map(|(_, vertices, normal)| (vertices.map(|p| p[1]), normal))
            .collect::<Vec<_>>()
    };
    let portal = faces([0, 0, 0]);
    assert_eq!(portal.len(), 2);
    assert!(portal.contains(&([12.0 / 16.0; 4], [0.0, 1.0, 0.0])));
    assert!(portal.contains(&([6.0 / 16.0; 4], [0.0, -1.0, 0.0])));
    let covered_gateway = faces([1, 0, 0]);
    assert_eq!(covered_gateway.len(), 5);
    assert!(
        !covered_gateway
            .iter()
            .any(|(_, normal)| *normal == [0.0, 1.0, 0.0])
    );
    assert_eq!(faces([2, 0, 0]).len(), 6);
    assert_eq!(faces([3, 0, 0]).len(), 5, "bottom slab covers the top face");
    assert_eq!(faces([4, 0, 0]).len(), 6, "unknown neighboring shape");
}

#[test]
fn detached_surface_caches_keep_original_sparse_palette_ids() {
    let scene = scene(vec![region(
        "sparse",
        [0; 3],
        [3, 1, 1],
        &[
            "example:unused",
            "example:unused",
            "example:unused",
            "minecraft:stone",
            "example:unused",
            "minecraft:glass",
            "example:unused",
            "minecraft:water",
        ],
        &[3, 5, 7],
    )]);
    let catalog = ColorBlockCatalog::default();
    let full = build_mesh(&scene, &catalog, &MeshLimits::default()).unwrap();
    let page = &full.pages[0];
    let (charged, _) = SurfaceCatalog::try_new(&scene, &catalog, |_| Ok(())).unwrap();
    for surfaces in [SurfaceCatalog::new(&scene, &catalog), charged] {
        let mut scratch = surfaces.scratch().unwrap();
        let mut index = 0;
        for x in 0..3 {
            for (quad, positions, normal) in scratch.faces(&surfaces, [x, 0, 0], |p| {
                region_palette_id(&scene.regions[0], p.map(i64::from)).map(|id| [0, id])
            }) {
                let expected = &page.quads[index];
                assert_eq!(positions, expected.positions(page));
                assert_eq!(normal, expected.normal(page));
                assert_eq!(
                    (
                        quad.color,
                        quad.uvs,
                        quad.ao,
                        quad.layer,
                        quad.texture,
                        quad.shade,
                    ),
                    (
                        expected.color,
                        expected.uvs,
                        expected.ao,
                        expected.layer,
                        expected.texture,
                        expected.shade,
                    )
                );
                index += 1;
            }
        }
        assert_eq!(index, page.quads.len());
    }
}

#[test]
fn each_cell_returns_the_original_ordered_surfaces_including_page_seams_and_fluids() {
    let mut values = vec![0; 18 * 2 * 3];
    for (i, v) in values.iter_mut().enumerate() {
        *v = (i % 5) as u32;
    }
    let r = region(
        "mixed",
        [-1, 0, 0],
        [18, 2, 3],
        &[
            "minecraft:air",
            "minecraft:stone",
            "minecraft:water",
            "minecraft:oak_stairs",
            "minecraft:glass",
        ],
        &values,
    );
    let scene = scene(vec![r]);
    let c = ColorBlockCatalog::default();
    let mesh = build_mesh(&scene, &c, &MeshLimits::default()).unwrap();
    let models = SurfaceCatalog::new(&scene, &c);
    let mut scratch = models.scratch().unwrap();
    for page in &mesh.pages {
        let mut i = 0;
        for y in 0..2 {
            for z in 0..3 {
                for x in 0..16 {
                    let world = [page.origin[0] + x, y, z];
                    for (q, pos, n) in scratch.faces(&models, world, |p| {
                        region_palette_id(&scene.regions[0], p.map(i64::from)).map(|id| [0, id])
                    }) {
                        let expected = &page.quads[i];
                        assert_eq!(pos, expected.positions(page));
                        assert_eq!(n, expected.normal(page));
                        assert_eq!(
                            (q.color, q.uvs, q.ao, q.layer, q.texture, q.shade),
                            (
                                expected.color,
                                expected.uvs,
                                expected.ao,
                                expected.layer,
                                expected.texture,
                                expected.shade
                            )
                        );
                        i += 1;
                    }
                }
            }
        }
        assert_eq!(i, page.quads.len());
    }
}

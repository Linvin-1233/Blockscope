mod support;
use blockscope_mesh::{
    ColorBlockCatalog, MeshLimits, SurfaceCatalog, build_mesh, region_palette_id,
};
use support::{region, scene};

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

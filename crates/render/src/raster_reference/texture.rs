use super::*;
use blockscope_material::{TextureFilter, TextureSet};
use blockscope_mesh::{BlockCatalog, RenderLayer};
struct Pattern;
impl BlockCatalog for Pattern {
    fn resolve(&self, s: &BlockStateKey) -> blockscope_mesh::ResolvedBlock {
        let mut model = ColorBlockCatalog::default().resolve(s);
        model.layer = RenderLayer::Cutout;
        for quad in &mut std::sync::Arc::make_mut(&mut model.model).quads {
            quad.texture = 0;
            quad.tint = blockscope_mesh::Rgba::WHITE;
        }
        model
    }
}

#[test]
fn two_by_two_alpha_texture_matches_every_supersample() {
    let mut textures = TextureSet::new();
    textures
        .insert_rgba(
            2,
            2,
            vec![
                250, 64, 28, 255, 0, 0, 0, 0, 32, 72, 250, 191, 12, 140, 0, 75,
            ],
        )
        .unwrap();
    let s = scene(vec![region(
        "a",
        [-1, 0, 0],
        [1; 3],
        &["minecraft:stone"],
        &[0],
    )]);
    let m = build_mesh(&s, &Pattern, &Default::default()).unwrap();
    for filter in [TextureFilter::Nearest, TextureFilter::Linear] {
        let o = RenderOptions {
            width: 48,
            height: 42,
            supersample: 2,
            yaw: 31.,
            elevation: 27.,
            texture_filter: filter,
            ..options()
        };
        let camera = Camera::new(&s.bounds, &o).unwrap();
        let mut data = vec![];
        let mut hit_count = 0;
        for y in 0..o.internal_height() {
            for x in 0..o.internal_width() {
                let reference = reference::trace(&m, &camera, &o, Some(&textures), x, y);
                let expect = reference::compose(&reference, [0.; 4]);
                hit_count += reference.len();
                data.extend(expect);
            }
        }
        assert!(hit_count > 0 && hit_count < data.len() / 4);
        let image = crate::rasterizer::downsample(
            &data,
            o.internal_width(),
            o.internal_height(),
            o.width,
            o.height,
            2,
            1,
        );
        let cpu = crate::render_mesh_with_textures(&s, &m, &o, &textures).unwrap();
        for (a, b) in image
            .as_chunks::<4>()
            .0
            .iter()
            .zip(cpu.rgba.as_chunks::<4>().0)
        {
            assert_eq!(a[3] > 0, b[3] > 0);
            assert!(a.iter().zip(b).all(|(x, y)| x.abs_diff(*y) <= 1));
        }
    }
}

mod support;

use blockscope_material::{TextureFilter, TextureSet};
use blockscope_mesh::{
    BlockCatalog, FaceDirection, MeshBuildOptions, NO_TEXTURE, Quad, RenderLayer, ResolvedBlock,
    Rgba, Vertex, build_mesh, build_mesh_with_options, full_cube_model,
};
use blockscope_render::{
    LightingProfile, RenderBackend, RenderOptions,
    band::{BandLayout, BandRenderer, Rows},
    dda::DdaRenderer,
    render_mesh_with_textures,
};
use blockscope_scene::{BlockStateKey, Scene};
use std::sync::Arc;

// Two adjacent faces fill a rectangular viewport. Their model UVs each start at zero.
struct Surface(u16);

impl BlockCatalog for Surface {
    fn resolve(&self, _: &BlockStateKey) -> ResolvedBlock {
        let mut model = full_cube_model();
        let quads = &mut Arc::make_mut(&mut model).quads;
        quads.retain(|q| q.face == FaceDirection::South);
        quads[0].texture = self.0;
        quads[0].tint = Rgba::new(18, 54, 90, 255);
        ResolvedBlock {
            model,
            color: Rgba::WHITE,
            layer: RenderLayer::Opaque,
            known: true,
        }
    }
}

fn view() -> (Scene, RenderOptions) {
    let scene = support::scene(vec![support::region(
        "screen",
        [0; 3],
        [2, 1, 1],
        &["test:surface"],
        &[0, 0],
    )]);
    let options = RenderOptions {
        width: 32,
        height: 16,
        padding: 0.,
        yaw: 0.,
        elevation: 0.,
        supersample: 2,
        threads: 2,
        backend: RenderBackend::Cpu,
        ..Default::default()
    };
    (scene, options)
}

#[test]
fn transparent_inputs_give_unlit_opaque_depth_with_distinct_layer_counts() {
    let (scene, options) = view();
    let mut textures = TextureSet::new();
    let sky = textures.insert_rgba(1, 1, vec![128, 128, 128, 0]).unwrap();
    let stars = textures.insert_rgba(1, 1, vec![64, 64, 64, 0]).unwrap();
    for (gateway, expected) in [(false, [84, 163, 174, 255]), (true, [90, 183, 216, 255])] {
        let effect = textures.insert_portal_effect(sky, stars, gateway).unwrap();
        let mut mesh = build_mesh(&scene, &Surface(effect), &Default::default()).unwrap();
        let page = &mut mesh.pages[0];
        for quad in &mut page.quads {
            quad.ao = [0, 1, 2, 3];
        }
        // A red sheet submitted last crosses the surface at the block boundary.
        let positions = [[0., 0., 0.], [2., 0., 2.], [2., 1., 2.], [0., 1., 0.]];
        page.quads.push(Quad::new(
            positions.map(|position| Vertex {
                position,
                uv: [0; 2],
            }),
            [0., 0., 1.],
            [255, 0, 0, 255],
            [3; 4],
            NO_TEXTURE,
            RenderLayer::Opaque,
            false,
            &mut page.float_positions,
            &mut page.float_normals,
        ));
        let image = render_mesh_with_textures(&scene, &mesh, &options, &textures).unwrap();
        for (i, pixel) in image.rgba.as_chunks::<4>().0.iter().enumerate() {
            let visible = if i % 32 < 16 {
                expected
            } else {
                [255, 0, 0, 255]
            };
            assert_eq!(*pixel, visible, "gateway={gateway}, pixel {i}");
        }
    }
}

#[test]
fn projected_pixel_centers_match_across_blocks_streams_bands_and_dda() {
    let (scene, mut options) = view();
    let mut textures = TextureSet::new();
    let sky = (0..4).flat_map(|i| [200 * (i % 2), 200 * (i / 2), 32, 0]);
    let stars = (0..16).flat_map(|i| {
        let (x, y) = (i % 4, i / 4);
        [8 + x * 24, 6 + y * 24, 8 + (x ^ y) * 16, 0]
    });
    let sky = textures.insert_rgba(2, 2, sky.collect()).unwrap();
    let stars = textures.insert_rgba(4, 4, stars.collect()).unwrap();
    for (gateway, filter, witness) in [
        (false, TextureFilter::Nearest, [62, 117, 90, 255]),
        (true, TextureFilter::Linear, [60, 138, 110, 255]),
    ] {
        let surface = Surface(textures.insert_portal_effect(sky, stars, gateway).unwrap());
        options.texture_filter = filter;
        let mesh = build_mesh(&scene, &surface, &Default::default()).unwrap();
        let full = render_mesh_with_textures(&scene, &mesh, &options, &textures).unwrap();
        let layout = BandLayout::new(&options, 5).unwrap();
        let mut rays = vec![];
        DdaRenderer::new(
            &scene,
            &surface,
            Some(&textures),
            &options,
            Default::default(),
        )
        .unwrap()
        .render(Rows::new(layout, |row: &[u8]| {
            rays.extend_from_slice(row);
            Ok(())
        }))
        .unwrap();
        // Phase-zero projection at the four internal centers of output pixel (22, 5).
        let offset = 4 * (5 * 32 + 22);
        assert_eq!(&rays[offset..offset + 4], witness);
        assert_eq!(full.rgba, rays);

        let merged = build_mesh_with_options(
            &scene,
            &surface,
            &Default::default(),
            MeshBuildOptions::GREEDY,
        )
        .unwrap();
        assert_eq!(merged.pages[0].quads.len(), 1);
        let stream = RenderOptions {
            force_streaming: true,
            lighting: LightingProfile::FlatV1,
            ..options.clone()
        };
        let streamed = render_mesh_with_textures(&scene, &merged, &stream, &textures).unwrap();
        assert_eq!(streamed.rgba, full.rgba);

        let mut bands =
            BandRenderer::with_budgets(&scene, &options, Some(&textures), 5, 1, 1).unwrap();
        bands.render_pages(&mesh.pages).unwrap();
        let mut replay = vec![];
        bands
            .finish(Rows::new(layout, |row: &[u8]| {
                replay.extend_from_slice(row);
                Ok(())
            }))
            .unwrap();
        assert_eq!(replay, full.rgba);
    }
}

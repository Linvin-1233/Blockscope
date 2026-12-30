use super::*;
use crate::Camera;
use blockscope_scene::Bounds;

#[test]
fn local_reject_counters_reconstruct_every_tested_sample() {
    let options = RenderOptions {
        width: 64,
        height: 64,
        yaw: 0.0,
        elevation: 0.0,
        supersample: 1,
        ..Default::default()
    };
    let camera = Camera::new(
        &Bounds {
            min: [0; 3],
            max_exclusive: [1, 1, 1],
        },
        &options,
    )
    .unwrap();
    let mut colors = vec![[0.0; 4]; 64 * 64];
    let mut depths = vec![f64::INFINITY; 64 * 64];
    let mut counters = TileCounters::new();
    // Exercise the diagnostic implementation even though the process-wide
    // switch is normally absent under parallel tests.
    counters.samples_enabled = true;
    let mut tile = TileBuffer {
        camera: &camera,
        x0: 0,
        y0: 0,
        width: 64,
        height: 64,
        colors: &mut colors,
        depths: &mut depths,
        counters: &mut counters,
        textures: None,
        filter: TextureFilter::Nearest,
    };
    let color = [[1.0; 4]; 3];
    let uvs = [[0.0; 2]; 3];
    let near = [[0., 0., 1.], [0., 1., 1.], [1., 1., 1.]].map(|p| camera.project(p));
    let far = [[0., 0., 0.], [0., 1., 0.], [1., 1., 0.]].map(|p| camera.project(p));
    tile.rasterize_triangle::<false>(
        &near,
        &color,
        &uvs,
        NO_TEXTURE,
        RenderLayer::Opaque,
        None,
        Sampling::Regular,
    );
    tile.rasterize_triangle::<false>(
        &far,
        &color,
        &uvs,
        NO_TEXTURE,
        RenderLayer::Opaque,
        None,
        Sampling::Regular,
    );
    tile.depths.fill(f64::INFINITY);
    tile.rasterize_triangle::<false>(
        &far,
        &[[1., 1., 1., 0.]; 3],
        &uvs,
        NO_TEXTURE,
        RenderLayer::Cutout,
        None,
        Sampling::Regular,
    );
    assert!(counters.samples[0].depth_rejected > 0);
    assert!(counters.samples[1].texture_rejected > 0);
    for class in counters.samples {
        assert_eq!(
            class.tested,
            class.depth_rejected + class.texture_rejected + class.written
        );
    }
}

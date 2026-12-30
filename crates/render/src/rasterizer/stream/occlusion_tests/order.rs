use super::*;
use crate::rasterizer::{project::project_pages, rasterize};

fn glass(mut xy: [[f32; 2]; 4], z: f32, red: bool, start: usize) -> MeshPage {
    xy.rotate_left(start);
    let mut p = page([0; 3], [0.; 4], z, RenderLayer::Translucent);
    p.quads[0] = Quad::new(
        xy.map(|[x, y]| Vertex {
            position: [x, y, z],
            uv: [0; 2],
        }),
        [0., 0., 1.],
        if red {
            [255, 0, 0, 128]
        } else {
            [0, 0, 255, 128]
        },
        [3; 4],
        NO_TEXTURE,
        RenderLayer::Translucent,
        false,
        &mut p.float_positions,
        &mut p.float_normals,
    );
    p
}

fn image(pages: &[MeshPage]) -> Vec<u8> {
    let opts = RenderOptions {
        width: 384,
        height: 384,
        supersample: 1,
        padding: 0.,
        yaw: 45.,
        elevation: 30.,
        threads: 1,
        ..Default::default()
    };
    let camera = camera(&opts, [0; 3]);
    let mut stats = RenderStatistics::default();
    let (q, t) = project_pages(pages, &camera, &opts, None, &mut stats, 1);
    let rgba = rasterize(&camera, &q, &t, &opts, &mut stats, None, None);
    for budget in [0, usize::MAX] {
        let streamed = render(pages, &opts, None, budget, true, true).0;
        assert!(streamed.rgba == rgba, "budget={budget}");
    }
    rgba
}

fn red_in_front(rgba: &[u8]) {
    let mut overlap = 0;
    let mut reversed = 0;
    for pixel in rgba.as_chunks::<4>().0 {
        if pixel[0] != 0 && pixel[2] != 0 {
            overlap += 1;
            reversed += usize::from(pixel[0] <= pixel[2]);
        }
    }
    assert!(overlap > 0);
    assert_eq!(reversed, 0, "of {overlap} overlapping samples");
}

const RECT: [[f32; 2]; 4] = [[2., 3.], [6., 3.], [6., 5.], [2., 5.]];

#[test]
fn off_center_glass_is_in_front_of_a_larger_parallel_face() {
    let small = [[4.5, 3.5], [5., 3.5], [5., 4.], [4.5, 4.]];
    red_in_front(&image(&[
        glass(RECT, 4., false, 0),
        glass(small, 4.0625, true, 0),
    ]));
}

#[test]
fn rotated_glass_order_is_independent_of_first_vertex() {
    let diamond = [[4., 3.5625], [4.78125, 4.], [4., 4.4375], [3.21875, 4.]];
    let mut first = None;
    for start in 0..4 {
        let rgba = image(&[
            glass(diamond, 4., false, 0),
            glass(diamond, 4.0625, true, start),
        ]);
        red_in_front(&rgba);
        assert!(first.get_or_insert_with(|| rgba.clone()) == &rgba);
    }
}

use super::*;
use crate::rasterizer::gpu::translucent::TranslucentParts;
use crate::rasterizer::project::push_page_translucent;
use blockscope_mesh::{MeshPage, Quad, Vertex};

#[test]
fn sorted_gpu_views_draw_both_back_triangles_before_offset_glass() {
    let options = RenderOptions {
        yaw: 45.,
        elevation: 30.,
        ..Default::default()
    };
    let camera = Camera::new(
        &Bounds {
            min: [0; 3],
            max_exclusive: [8; 3],
        },
        &options,
    )
    .unwrap();
    let mut page = MeshPage {
        origin: [0; 3],
        quads: vec![],
        float_positions: vec![],
        float_normals: vec![],
        instances: vec![],
    };
    for (x, y, w, h, z, red) in [(2., 3., 4., 2., 4., 0), (4.5, 3.5, 0.5, 0.5, 4.0625, 255)] {
        page.quads.push(Quad::new(
            [[x, y, z], [x + w, y, z], [x + w, y + h, z], [x, y + h, z]].map(|position| Vertex {
                position,
                uv: [0; 2],
            }),
            [0., 0., 1.],
            [red, 0, 255 - red, 128],
            [3; 4],
            NO_TEXTURE,
            RenderLayer::Translucent,
            false,
            &mut page.float_positions,
            &mut page.float_normals,
        ));
    }
    let mesh = Mesh {
        pages: vec![page],
        statistics: Default::default(),
        states: vec![],
        state_names: vec![],
    };
    let mut orders = vec![];
    for resident in [false, true] {
        let mut triangles = vec![];
        let mut stats = RenderStatistics::default();
        let mut store = TranslucentStore::new(-10., 10.);
        if resident {
            ResidentTranslucent::build(&mesh, options.lighting).project(
                &camera,
                &mut stats,
                &mut triangles,
                &mut store.parallel,
            );
        } else {
            push_page_translucent(
                &mesh.pages[0],
                &camera,
                &options,
                &mut stats,
                &mut triangles,
                Some(&mut store.parallel),
            );
        }
        store.push_many(triangles).unwrap();
        let TranslucentParts::Memory(sorted) = store.finish().unwrap() else {
            unreachable!()
        };
        orders.push(sorted.iter().map(|t| t.color[0]).collect::<Vec<_>>());
    }
    assert_eq!(orders, [[0, 0, 255, 255]; 2]);
}

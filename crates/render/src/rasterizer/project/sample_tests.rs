use super::*;
use blockscope_mesh::{Quad, Vertex};
use blockscope_scene::Bounds;

fn projected_records(
    layer: RenderLayer,
    precision: RenderPrecision,
    right: f32,
    target_x: f64,
    supersample: u32,
) -> (usize, usize) {
    let options = RenderOptions {
        width: 32,
        height: 32,
        supersample,
        padding: 0.0,
        yaw: 0.0,
        elevation: 0.0,
        camera_target: Some([target_x, 0.0, 0.0]),
        precision,
        ..Default::default()
    };
    let bounds = Bounds {
        min: [-16, -16, -1],
        max_exclusive: [16, 16, 1],
    };
    let camera = Camera::new(&bounds, &options).unwrap();
    let mut page = MeshPage {
        origin: [0; 3],
        quads: vec![],
        float_positions: vec![],
        float_normals: vec![],
        instances: vec![],
    };
    let vertices =
        [[0.125, -0.25], [right, -0.25], [right, 0.75], [0.125, 0.75]].map(|[x, y]| Vertex {
            position: [x, y, 0.0],
            uv: [0; 2],
        });
    page.quads.push(Quad::new(
        vertices,
        [0.0, 0.0, 1.0],
        [255; 4],
        [3; 4],
        NO_TEXTURE,
        layer,
        false,
        &mut page.float_positions,
        &mut page.float_normals,
    ));
    let mut stats = RenderStatistics::default();
    let (table, transparent) = project_pages(&[page], &camera, &options, None, &mut stats, 1);
    assert_eq!(stats.triangles, 2);
    let solid = match table {
        QuadTable::Planar(_) => unreachable!("non-streaming projection"),
        QuadTable::Exact(quads) => quads.len(),
        QuadTable::Fast(quads) => quads.len(),
    };
    (solid, transparent.len())
}

#[test]
fn projections_between_sample_columns_create_no_records() {
    for layer in [
        RenderLayer::Opaque,
        RenderLayer::Cutout,
        RenderLayer::Translucent,
    ] {
        let visible = if layer == RenderLayer::Translucent {
            (0, 2)
        } else {
            (1, 0)
        };
        for precision in [RenderPrecision::Exact, RenderPrecision::Fast] {
            assert_eq!(projected_records(layer, precision, 0.375, 0.0, 1), (0, 0));
            assert_eq!(projected_records(layer, precision, 0.375, 0.0, 2), visible);
            assert_eq!(projected_records(layer, precision, 0.5, 0.0, 1), visible);
        }
    }
}

#[test]
fn a_stored_f32_edge_can_round_onto_a_sample_center() {
    // Only fast mode rounds this reversible quad onto the closed boundary.
    let offset = 2.0f64.powi(-24);
    assert_eq!(
        projected_records(RenderLayer::Opaque, RenderPrecision::Exact, 0.5, offset, 1),
        (0, 0)
    );
    assert_eq!(
        projected_records(RenderLayer::Opaque, RenderPrecision::Fast, 0.5, offset, 1),
        (1, 0)
    );
    assert_eq!(
        projected_records(
            RenderLayer::Translucent,
            RenderPrecision::Exact,
            0.5,
            offset,
            1
        ),
        (0, 0)
    );
    assert_eq!(
        projected_records(
            RenderLayer::Translucent,
            RenderPrecision::Fast,
            0.5,
            offset,
            1
        ),
        (0, 2)
    );
}

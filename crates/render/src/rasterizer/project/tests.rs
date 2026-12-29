use super::{QuadRender, Triangle};

#[test]
fn translucent_triangle_stays_compact() {
    // Twelve million retained triangles are the dominant textured path
    // cost; keep a regression from silently widening this struct.
    assert!(std::mem::size_of::<Triangle>() <= 72);
}

#[test]
fn fast_quad_table_is_compact() {
    assert_eq!(std::mem::size_of::<QuadRender<[f64; 3]>>(), 128);
    assert_eq!(std::mem::size_of::<QuadRender<[f32; 3]>>(), 80);
}

#[test]
fn billboard_quads_are_kept_and_face_the_camera() {
    use crate::{RenderOptions, RenderPrecision};
    use blockscope_mesh::{BillboardMode, MeshPage, Quad, RenderLayer, Vertex};
    use blockscope_scene::Bounds;

    let page = MeshPage {
        origin: [0, 0, 0],
        quads: vec![
            Quad::new(
                [
                    Vertex {
                        position: [-0.5, -0.5, 0.0],
                        uv: [0, 0],
                    },
                    Vertex {
                        position: [0.5, -0.5, 0.0],
                        uv: [4096, 0],
                    },
                    Vertex {
                        position: [0.5, 0.5, 0.0],
                        uv: [4096, 4096],
                    },
                    Vertex {
                        position: [-0.5, 0.5, 0.0],
                        uv: [0, 4096],
                    },
                ],
                [0.0, 0.0, 1.0],
                [255; 4],
                [3; 4],
                blockscope_mesh::NO_TEXTURE,
                RenderLayer::Opaque,
                false,
                &mut Vec::new(),
                &mut Vec::new(),
            )
            .with_billboard(BillboardMode::Center),
        ],
        float_positions: Vec::new(),
        float_normals: Vec::new(),
        instances: Vec::new(),
    };
    let camera = crate::Camera::new(
        &Bounds {
            min: [-4, -4, -4],
            max_exclusive: [4, 4, 4],
        },
        &RenderOptions {
            yaw: 0.0,
            elevation: 0.0,
            supersample: 1,
            width: 64,
            height: 64,
            precision: RenderPrecision::Exact,
            ..Default::default()
        },
    )
    .unwrap();
    let mut stats = crate::RenderStatistics::default();
    let (quads, _) = super::project_pages(
        &[page],
        &camera,
        &RenderOptions {
            yaw: 0.0,
            elevation: 0.0,
            supersample: 1,
            width: 64,
            height: 64,
            precision: RenderPrecision::Exact,
            ..Default::default()
        },
        None,
        &mut stats,
        1,
    );
    assert_eq!(
        match quads {
            super::QuadTable::Planar(_) => unreachable!("non-streaming projection"),
            super::QuadTable::Exact(quads) => quads.len(),
            super::QuadTable::Fast(quads) => quads.len(),
        },
        1
    );
    assert_eq!(stats.culled_backfaces, 0);
}

#[cfg(feature = "gpu")]
#[test]
fn depth_record_round_trips() {
    let triangle = Triangle::for_test(1.25);
    let record = triangle.encode_depth_record();
    let decoded = Triangle::decode_depth_record(&record);

    assert_eq!(decoded.depth_key, triangle.depth_key);
    assert_eq!(decoded.points, triangle.points);
    assert_eq!(decoded.color, triangle.color);
    assert_eq!(decoded.shade, triangle.shade);
    assert_eq!(decoded.ao, triangle.ao);
    assert_eq!(decoded.uvs, triangle.uvs);
    assert_eq!(decoded.texture, triangle.texture);
}

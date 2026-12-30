use blockscope_entity_mesh::EntityQuad;
use blockscope_mesh::{BillboardMode, Quad, RenderLayer};

#[test]
fn original_quad_literals_and_exhaustive_patterns_compile() {
    let entity = EntityQuad {
        positions: [[0.; 3]; 4],
        normal: [0., 1., 0.],
        uv: [[0.; 2]; 4],
        texture: 0,
        color: [255; 4],
        layer: RenderLayer::Opaque,
        shade: false,
        billboard: BillboardMode::None,
    };
    let EntityQuad {
        positions,
        normal,
        uv,
        texture,
        color,
        layer,
        shade,
        billboard,
    } = entity;
    let mut pages = blockscope_entity_mesh::PageBuilder::new(Default::default());
    pages
        .push(
            [0; 3], positions, normal, uv, texture, color, layer, shade, billboard,
        )
        .unwrap();
    let packed = pages.finish().pop().unwrap().quads.pop().unwrap();
    let Quad {
        positions,
        normal,
        uvs,
        color,
        ao,
        texture,
        layer,
        shade,
        billboard,
    } = packed.clone();
    assert_eq!(
        packed,
        Quad {
            positions,
            normal,
            uvs,
            color,
            ao,
            texture,
            layer,
            shade,
            billboard
        }
    );
}

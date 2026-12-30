use crate::Transform;
use crate::quad::EntityQuad;
use blockscope_mesh::{BillboardMode, NO_TEXTURE, Rgba};
use blockscope_text::{TextComponent, TextOptions, TextQuad, TextSnapshot};

pub fn component_quads(
    component: &TextComponent,
    snapshot: &TextSnapshot,
    options: &TextOptions,
    transform: Transform,
    texture_offset: u16,
) -> Vec<EntityQuad> {
    let mut quads = Vec::new();
    try_component_quads(
        component,
        snapshot,
        options,
        transform,
        texture_offset,
        BillboardMode::None,
        |quad| {
            quads.push(quad);
            Ok::<_, std::convert::Infallible>(())
        },
    )
    .unwrap_or_else(|never| match never {});
    quads
}

pub(crate) fn try_component_quads<E>(
    component: &TextComponent,
    snapshot: &TextSnapshot,
    options: &TextOptions,
    transform: Transform,
    texture_offset: u16,
    billboard: BillboardMode,
    mut emit: impl FnMut(EntityQuad) -> Result<(), E>,
) -> Result<(), E> {
    snapshot.try_for_each_quad(component, options, None, |layout, quad| {
        let mut quad = text_quad(
            &quad,
            layout.width,
            layout.height,
            billboard,
            texture_offset,
        );
        quad.transform(transform);
        emit(quad)
    })?;
    Ok(())
}

fn text_quad(
    quad: &TextQuad,
    width: f32,
    height: f32,
    billboard: BillboardMode,
    text_offset: u16,
) -> EntityQuad {
    let background = quad.vertices[0][1] < 0.0;
    let z = if background { -0.00025 } else { 0.0 };
    let order = [3usize, 2, 1, 0];
    let positions = order.map(|index| {
        let [x, y] = quad.vertices[index];
        [
            (x + 1.0 - width / 2.0) * 0.025,
            ((height - 1.0) - y) * 0.025,
            z,
        ]
    });
    let uv = order.map(|index| quad.uv[index]);
    EntityQuad {
        positions: positions.map(|position| position.map(f64::from)),
        normal: [0.0, 0.0, 1.0],
        uv,
        texture: quad.texture.checked_add(text_offset).unwrap_or(NO_TEXTURE),
        color: quad.tint.to_array(),
        layer: quad.layer,
        shade: false,
        billboard,
        display_scale: Default::default(),
    }
}

pub fn color_from_argb(value: i64) -> Rgba {
    let value = value as u32;
    Rgba::new(
        ((value >> 16) & 0xFF) as u8,
        ((value >> 8) & 0xFF) as u8,
        (value & 0xFF) as u8,
        ((value >> 24) & 0xFF) as u8,
    )
}

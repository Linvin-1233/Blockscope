use crate::Transform;
use blockscope_mesh::{BillboardMode, ModelQuad, RenderLayer, Rgba};

/// One entity-space quad in block units. Vertices are expected in
/// bottom-left, bottom-right, top-right, top-left order when `billboard` is set.
#[derive(Debug, Clone, PartialEq)]
pub struct EntityQuad {
    pub positions: [[f64; 3]; 4],
    pub normal: [f64; 3],
    pub uv: [[f32; 2]; 4],
    pub texture: u16,
    pub color: [u8; 4],
    pub layer: RenderLayer,
    pub shade: bool,
    pub billboard: BillboardMode,
    pub display_scale: blockscope_mesh::DisplayScale,
}

impl EntityQuad {
    pub fn new(
        positions: [[f64; 3]; 4],
        normal: [f64; 3],
        uv: [[f32; 2]; 4],
        texture: u16,
        color: Rgba,
        layer: RenderLayer,
        shade: bool,
    ) -> Self {
        Self {
            positions,
            normal,
            uv,
            texture,
            color: color.to_array(),
            layer,
            shade,
            billboard: BillboardMode::None,
            display_scale: Default::default(),
        }
    }

    pub fn with_billboard(mut self, billboard: BillboardMode) -> Self {
        self.billboard = billboard;
        self
    }

    pub fn transform(&mut self, transform: Transform) {
        // Cofactors implement the inverse transpose, including sheared nested scales.
        let cross = |a: [f64; 3], b: [f64; 3]| {
            [
                a[1] * b[2] - a[2] * b[1],
                a[2] * b[0] - a[0] * b[2],
                a[0] * b[1] - a[1] * b[0],
            ]
        };
        let x = transform.apply_vector([1.0, 0.0, 0.0]);
        let y = transform.apply_vector([0.0, 1.0, 0.0]);
        let z = transform.apply_vector([0.0, 0.0, 1.0]);
        let cofactors = [cross(y, z), cross(z, x), cross(x, y)];
        let determinant: f64 = x.iter().zip(cofactors[0]).map(|(a, b)| a * b).sum();
        for position in &mut self.positions {
            *position = transform.apply_point(*position);
        }
        self.normal = std::array::from_fn(|axis| {
            (0..3)
                .map(|i| cofactors[i][axis] * self.normal[i])
                .sum::<f64>()
                * if determinant < 0.0 { -1.0 } else { 1.0 }
        });
        if determinant < 0.0 {
            // Keep each UV attached to its vertex while restoring outward winding.
            self.positions.reverse();
            self.uv.reverse();
        }
        let length = (self.normal[0] * self.normal[0]
            + self.normal[1] * self.normal[1]
            + self.normal[2] * self.normal[2])
            .sqrt();
        if length.is_finite() && length > 0.0 {
            self.normal = [
                self.normal[0] / length,
                self.normal[1] / length,
                self.normal[2] / length,
            ];
        }
    }

    /// Convert a mesh quad. `scale` is `1/16` for block/model units and `1.0`
    /// for item quads, which are already in block units.
    pub fn from_model_quad(quad: &ModelQuad, scale: f64, fallback_layer: RenderLayer) -> Self {
        Self {
            positions: quad
                .vertices
                .map(|vertex| vertex.map(|value| f64::from(value) * scale)),
            normal: quad.normal.map(f64::from),
            uv: quad.uv,
            texture: quad.texture,
            color: quad.tint.to_array(),
            layer: quad.layer.unwrap_or(fallback_layer),
            shade: quad.shade,
            billboard: BillboardMode::None,
            display_scale: Default::default(),
        }
    }
}

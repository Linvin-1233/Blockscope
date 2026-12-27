use super::Camera;
use blockscope_material::{PortalEffect, TextureFilter};
use std::sync::LazyLock;

struct Layer {
    scaled_cos: f32,
    scaled_sin: f32,
    offset_u: f32,
    tint: [f32; 3],
}

// At GameTime=0 each projected layer reduces to one fixed 2D similarity transform.
// Preserve the single-precision angle before taking sin/cos, even for full turns.
static LAYERS: LazyLock<[Layer; 16]> = LazyLock::new(|| {
    // The legacy 48-bit Java sequence reproduces all 16 RGB weights to the six
    // decimal places used by the 1.20–26.3 clients. The sky shares the first tint.
    const MULTIPLIER: u64 = 0x5DEECE66D;
    let mut seed = 31_100 ^ MULTIPLIER;
    std::array::from_fn(|index| {
        let gain = if index == 0 {
            0.15
        } else {
            2.0 / (18 - index) as f64
        };
        let tint = [0.1, 0.4, 0.5].map(|base| {
            seed = seed.wrapping_mul(MULTIPLIER).wrapping_add(11) & ((1 << 48) - 1);
            let jitter = (seed >> 24) as f64 / (1 << 25) as f64;
            (((base + jitter) * gain * 1e6).round() / 1e6) as f32
        });
        let n = (index + 1) as f32;
        let (sin, cos) = (n * (8642.0 * n + 18.0)).to_radians().sin_cos();
        let scale = 4.5 - 0.25 * n;
        Layer {
            scaled_cos: scale * cos,
            scaled_sin: scale * sin,
            offset_u: 0.25 + 8.5 / n,
            tint,
        }
    })
});

// Two vec4s per layer in the GPU atlas table. Share the exact f32 transforms
// and weights with the CPU instead of recomputing trigonometry per fragment.
#[cfg(feature = "gpu")]
pub(crate) fn gpu_portal_layers() -> [[[f32; 4]; 2]; 16] {
    LAYERS.each_ref().map(|layer| {
        let [r, g, b] = layer.tint;
        [
            [layer.scaled_cos, layer.scaled_sin, layer.offset_u, 0.25],
            [r, g, b, 0.0],
        ]
    })
}

impl Camera {
    pub(crate) fn sample_portal(
        &self,
        effect: PortalEffect<'_>,
        [x, y]: [f64; 2],
        filter: TextureFilter,
    ) -> [f32; 4] {
        // The projected coordinates after division by w have a bottom-left origin.
        // Both paths supply pixel centers in the full supersampled frame.
        let u = (x / self.width) as f32;
        let v = (1.0 - y / self.height) as f32;
        let layers = &LAYERS[..usize::from(effect.layers)];
        let sky = effect
            .sky
            .sample([u, v], filter)
            .expect("validated portal sky");
        let mut rgb: [f32; 3] = std::array::from_fn(|i| sky[i] * layers[0].tint[i]);
        for layer in layers {
            let uv = [
                u * layer.scaled_cos - v * layer.scaled_sin + layer.offset_u,
                u * layer.scaled_sin + v * layer.scaled_cos + 0.25,
            ];
            let texel = effect
                .portal
                .sample(uv, filter)
                .expect("validated portal texture");
            for i in 0..3 {
                rgb[i] += texel[i] * layer.tint[i];
            }
        }
        [rgb[0], rgb[1], rgb[2], 1.0]
    }
}

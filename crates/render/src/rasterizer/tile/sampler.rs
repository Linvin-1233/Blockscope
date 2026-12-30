use blockscope_material::{Texture, TextureFilter, TextureSet};

#[derive(Clone, Copy)]
pub(in crate::rasterizer) struct Sampler<'a> {
    texture: &'a Texture,
    filter: TextureFilter,
    texels: Option<&'a [[f32; 4]; 256]>,
}

impl<'a> Sampler<'a> {
    #[inline]
    pub(in crate::rasterizer) fn new(
        set: &'a TextureSet,
        id: u16,
        filter: TextureFilter,
    ) -> Option<Self> {
        let texture = set.get(id)?;
        let texels = if filter == TextureFilter::Nearest {
            set.nearest16(id)
        } else {
            None
        };
        Some(Self {
            texture,
            filter,
            texels,
        })
    }
    #[inline]
    pub(in crate::rasterizer) fn sample(self, uv: [f32; 2]) -> Option<[f32; 4]> {
        if let Some(texels) = self.texels
            && (0.0..1.0).contains(&uv[0])
            && (0.0..1.0).contains(&uv[1])
        {
            // Multiplication by 16 shifts the exponent exactly; neither index reaches 16.
            let x = (uv[0] * 16.) as usize;
            let y = (uv[1] * 16.) as usize;
            Some(texels[y * 16 + x])
        } else {
            self.texture.sample(uv, self.filter)
        }
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[test]
fn nearest16_preserves_every_channel_and_wrapped_samples() {
    let mut set = TextureSet::new();
    let rgba = (0..=255u8)
        .flat_map(|c| [c, 255 - c, c.rotate_left(1), c ^ 127])
        .collect();
    let id = set.insert_rgba(16, 16, rgba).unwrap();
    let sampler = Sampler::new(&set, id, TextureFilter::Nearest).unwrap();
    assert!(sampler.texels.is_some());
    for i in 0..256 {
        let uv = [(i % 16) as f32 / 16., (i / 16) as f32 / 16.];
        assert_eq!(
            sampler.sample(uv),
            sampler.texture.sample(uv, TextureFilter::Nearest),
            "{uv:?}"
        );
    }
    for filter in [TextureFilter::Nearest, TextureFilter::Linear] {
        let sampler = Sampler::new(&set, id, filter).unwrap();
        for uv in [
            [1., 0.5],
            [-0.01, 1.1],
            [1f32.next_down(), 0.33],
            [0.11, 0.27],
        ] {
            assert_eq!(sampler.sample(uv), sampler.texture.sample(uv, filter));
        }
    }
}

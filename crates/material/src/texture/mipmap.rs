use super::{Texture, TextureSet};
use std::sync::OnceLock;

#[derive(Debug, Default)]
pub(super) struct Budget {
    pub(super) bytes: u64,
    failures: u64,
}

// A ripmap: powers of two independently along U and V. Allocate only
// requested levels, sharing the square part of each reduction chain.
#[derive(Debug)]
pub(super) struct Levels {
    columns: usize,
    cutout: bool,
    images: Vec<OnceLock<Texture>>,
}

impl TextureSet {
    /// Renderers compare before and after drawing so an allocation failure
    /// cannot silently turn a textured face into an untextured one.
    pub fn mipmap_failures(&self) -> u64 {
        self.mipmap_budget
            .lock()
            .expect("mipmap budget poisoned")
            .failures
    }

    pub fn minified(&self, id: u16, footprint: [f64; 2]) -> Option<&Texture> {
        let base = self.get(id)?;
        let level = |size: u32, step: f64| {
            let n = (step * f64::from(size)).ceil() as u32;
            (32 - n.saturating_sub(1).leading_zeros()).min(size.trailing_zeros()) as usize
        };
        let u = level(base.width, footprint[0]);
        let v = level(base.height, footprint[1]);
        if u == 0 && v == 0 {
            return Some(base);
        }
        let levels = self.mipmaps[id as usize].get_or_init(|| {
            let columns = base.width.trailing_zeros() as usize + 1;
            let rows = base.height.trailing_zeros() as usize + 1;
            Levels {
                columns,
                cutout: base.rgba.as_chunks::<4>().0.iter().any(|c| c[3] == 0),
                images: (0..columns * rows).map(|_| OnceLock::new()).collect(),
            }
        });
        levels.get(self, base, u, v)
    }
}

impl Levels {
    fn get<'a>(
        &'a self,
        set: &TextureSet,
        base: &'a Texture,
        u: usize,
        v: usize,
    ) -> Option<&'a Texture> {
        if u == 0 && v == 0 {
            return Some(base);
        }
        let image = &self.images[v * self.columns + u];
        if let Some(texture) = image.get() {
            return Some(texture);
        }
        let dx = usize::from(u >= v);
        let dy = usize::from(v >= u);
        let src = self.get(set, base, u - dx, v - dy)?;
        let width = src.width >> dx;
        let height = src.height >> dy;
        let size = u64::from(width) * u64::from(height) * 4;
        // Only misses take the lock. Resolve parents first, then recheck so
        // concurrent tiles never reserve twice or cache a failed request.
        let mut budget = set.mipmap_budget.lock().expect("mipmap budget poisoned");
        if let Some(texture) = image.get() {
            return Some(texture);
        }
        if set.bytes + budget.bytes + size > set.byte_limit {
            budget.failures += 1;
            set.budget.record_error(crate::MaterialError::limit(
                "decoded texture set exceeds byte limit",
            ));
            return None;
        }
        let Ok(reservation) = set.budget.reserve(size) else {
            budget.failures += 1;
            return None;
        };
        Some(image.get_or_init(|| {
            let mut rgba = Vec::with_capacity(size as usize);
            static GAMMA: OnceLock<[f32; 256]> = OnceLock::new();
            let gamma =
                GAMMA.get_or_init(|| std::array::from_fn(|i| (i as f64 / 255.).powf(2.2) as f32));
            for y in 0..height as usize {
                for x in 0..width as usize {
                    let mut sum = [0f32; 4];
                    for j in 0..=dy {
                        for i in 0..=dx {
                            let p = (((y << dy) + j) * src.width as usize + (x << dx) + i) * 4;
                            let pixel = &src.rgba[p..p + 4];
                            // Minecraft 1.21: transparent texels contribute zero
                            // to all channels but still count in the divisor.
                            if pixel[3] != 0 {
                                for k in 0..4 {
                                    sum[k] += gamma[pixel[k] as usize];
                                }
                            }
                        }
                    }
                    let mut pixel = sum.map(|s| {
                        let mean = s / (1 << (dx + dy)) as f32;
                        (255. * f64::from(mean).powf(0.454545)) as u8
                    });
                    if self.cutout && pixel[3] < 96 {
                        pixel[3] = 0;
                    }
                    rgba.extend(pixel);
                }
            }
            budget.bytes += size;
            reservation.commit();
            Texture {
                width,
                height,
                rgba,
            }
        }))
    }
}

use super::tile::SampleClassCounters;

#[derive(Default, Clone, Copy)]
pub(super) struct PixelCounters {
    pub(super) samples: [SampleClassCounters; 4],
}

impl PixelCounters {
    pub(super) fn add(&mut self, samples: &[SampleClassCounters; 4]) {
        for (target, source) in self.samples.iter_mut().zip(samples) {
            target.tested += source.tested;
            target.depth_rejected += source.depth_rejected;
            target.texture_rejected += source.texture_rejected;
            target.written += source.written;
        }
    }

    pub(super) fn print(&self) {
        if std::env::var_os("BLOCKSCOPE_PIXEL_COUNTS").is_none() {
            return;
        }
        let classes = self.samples.map(|class| {
            format!(
                "{{\"tested\":{},\"depthRejected\":{},\"textureOrEdgeRejected\":{},\"written\":{}}}",
                class.tested, class.depth_rejected, class.texture_rejected, class.written,
            )
        });
        eprintln!(
            "pixel counts {{\"classes\":[\"opaque\",\"cutout\",\"translucent\",\"special\"],\"counts\":[{}]}}",
            classes.join(","),
        );
    }
}

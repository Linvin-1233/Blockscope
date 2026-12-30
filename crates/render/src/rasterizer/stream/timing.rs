use std::time::{Duration, Instant};

// The bare WASM runtime has no diagnostic clock or threads.
// See crates/render/src/rasterizer/wasm-streaming.adr.md.
pub(super) const BARE_WASM: bool = cfg!(all(target_arch = "wasm32", target_os = "unknown"));

pub(super) fn timer() -> Option<Instant> {
    (!BARE_WASM).then(Instant::now)
}

pub(super) struct ResolveTiming {
    pub(super) writer_join: Duration,
    pub(super) writer_flush: Duration,
    pub(super) bucket_read: Duration,
    pub(super) bucket_render: Duration,
    pub(super) bucket_drop: Duration,
    pub(super) scope_exit: Duration,
    pub(super) tempdir_cleanup: Duration,
    started: Option<Instant>,
    buckets: Vec<BucketTiming>,
}

struct BucketTiming {
    index: u32,
    bytes: u64,
    read: Duration,
    render: Duration,
    drop: Duration,
}

impl ResolveTiming {
    pub(super) fn new(enabled: bool) -> Self {
        Self {
            writer_join: Duration::ZERO,
            writer_flush: Duration::ZERO,
            bucket_read: Duration::ZERO,
            bucket_render: Duration::ZERO,
            bucket_drop: Duration::ZERO,
            scope_exit: Duration::ZERO,
            tempdir_cleanup: Duration::ZERO,
            started: enabled.then(Instant::now),
            buckets: Vec::new(),
        }
    }

    pub(super) fn timer(&self) -> Option<Instant> {
        self.started.map(|_| Instant::now())
    }

    pub(super) fn elapsed(started: Option<Instant>) -> Duration {
        started.map_or(Duration::ZERO, |started| started.elapsed())
    }

    pub(super) fn rows(&mut self, bytes: u64, elapsed: Duration) {
        self.bucket(0, bytes, Duration::ZERO, elapsed, Duration::ZERO);
    }

    pub(super) fn bucket(
        &mut self,
        index: u32,
        bytes: u64,
        read: Duration,
        render: Duration,
        drop: Duration,
    ) {
        self.bucket_read += read;
        self.bucket_render += render;
        if self.started.is_some() {
            self.buckets.push(BucketTiming {
                index,
                bytes,
                read,
                render,
                drop,
            });
        }
    }

    pub(super) fn print(&self, resolve: Duration) {
        if self.started.is_none() {
            return;
        }
        eprintln!(
            "stream resolve timing: writer_join={:.6}s writer_flush={:.6}s bucket_read={:.6}s bucket_render={:.6}s bucket_drop={:.6}s scope_exit={:.6}s tempdir_cleanup={:.6}s resolve={:.6}s",
            self.writer_join.as_secs_f64(),
            self.writer_flush.as_secs_f64(),
            self.bucket_read.as_secs_f64(),
            self.bucket_render.as_secs_f64(),
            self.bucket_drop.as_secs_f64(),
            self.scope_exit.as_secs_f64(),
            self.tempdir_cleanup.as_secs_f64(),
            resolve.as_secs_f64(),
        );
        for bucket in &self.buckets {
            eprintln!(
                "stream bucket timing: index={} bytes={} read={:.6}s render={:.6}s drop={:.6}s",
                bucket.index,
                bucket.bytes,
                bucket.read.as_secs_f64(),
                bucket.render.as_secs_f64(),
                bucket.drop.as_secs_f64(),
            );
        }
    }
}

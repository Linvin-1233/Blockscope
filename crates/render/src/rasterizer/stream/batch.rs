use super::{MeshPage, RenderError, ResolveTiming, StreamingRenderer, timer};
use blockscope_mesh::MeshBatchSink;
use std::ops::ControlFlow;
use std::time::Duration;

enum PendingProjection {
    Untried { last_batch: usize },
    Ready,
    Missed,
}

/// Keep whole mesh batches together until the next one would exceed the draw budget.
pub struct BatchedRenderer<'r, 'a> {
    renderer: &'r mut StreamingRenderer<'a>,
    pending: Vec<MeshPage>,
    quads: usize,
    limit: usize,
    exclusive_batch_quads: usize,
    projection: PendingProjection,
    submitted: u64,
    draw_time: Duration,
}

impl<'a> StreamingRenderer<'a> {
    /// Omit samples of fully rejected faces from owner-filtered stream statistics.
    /// Identical draw boundaries keep the rejection decisions worker-independent.
    pub fn batched_visible(
        &mut self,
        draw_limit: usize,
        exclusive_batch_quads: usize,
    ) -> BatchedRenderer<'_, 'a> {
        self.completed_depth.skip_hidden_counts = true;
        self.batched_with_limits(draw_limit, exclusive_batch_quads)
    }

    /// Project and rasterize the next contiguous run of mesh pages.
    pub fn render_pages(&mut self, pages: &[MeshPage]) -> Result<(), RenderError> {
        if pages.is_empty() {
            return Ok(());
        }
        self.project_pages(pages);
        self.draw_projected()
    }

    /// Accumulate ordered mesh batches; call `finish` before resolving the image.
    pub fn batched(&mut self, limit: usize) -> BatchedRenderer<'_, 'a> {
        self.batched_with_limits(limit, limit)
    }

    /// Merge up to `draw_limit` on native workers, keeping input batches at or
    /// above `exclusive_batch_quads` in their own draw. Only WASM needs
    /// the smaller draw budget; native depth rejection depends on these cuts.
    pub fn batched_with_limits(
        &mut self,
        draw_limit: usize,
        exclusive_batch_quads: usize,
    ) -> BatchedRenderer<'_, 'a> {
        let limit = if cfg!(target_arch = "wasm32") {
            exclusive_batch_quads
        } else {
            draw_limit
        };
        BatchedRenderer {
            renderer: self,
            pending: Vec::new(),
            quads: 0,
            limit,
            exclusive_batch_quads,
            projection: PendingProjection::Untried { last_batch: 0 },
            submitted: 0,
            draw_time: Duration::ZERO,
        }
    }
}

impl MeshBatchSink<RenderError> for BatchedRenderer<'_, '_> {
    fn parallel_entity_filter(&self) -> Option<impl Fn([f32; 3], u16) -> bool + Sync + '_> {
        let camera = &self.renderer.camera;
        let textures = self.renderer.textures;
        Some(move |normal, texture| {
            super::super::project::visible_normal(camera, normal, textures, texture).is_some()
        })
    }

    fn keep_entity_face(&self, normal: [f32; 3], texture: u16) -> bool {
        self.parallel_entity_filter().unwrap()(normal, texture)
    }

    fn prepare(&mut self, workers: usize, quads: usize) -> Option<impl FnOnce() + Send + '_> {
        let PendingProjection::Untried { last_batch } = self.projection else {
            return None;
        };
        // A solid interior can have a huge upper bound but emit almost nothing.
        // Wait until another batch like the last one could fill the draw.
        if workers != self.renderer.threads
            || !self.would_overflow(quads)
            || last_batch < self.limit - self.quads
        {
            return None;
        }
        Some(|| {
            self.renderer.project_pages(&self.pending);
            self.projection = PendingProjection::Ready;
        })
    }

    fn push(&mut self, mut pages: Vec<MeshPage>) -> ControlFlow<RenderError> {
        let quads = pages.iter().map(|page| page.quads.len()).sum::<usize>();
        if quads == 0 {
            return ControlFlow::Continue(());
        }
        let exclusive = quads >= self.exclusive_batch_quads;
        if !self.pending.is_empty() && (exclusive || self.would_overflow(quads)) {
            self.flush()?;
        }
        // A merge invalidates the prepared slices. Project the combined draw
        // once at flush instead of repeatedly projecting a growing prefix.
        self.projection = match self.projection {
            PendingProjection::Untried { .. } => PendingProjection::Untried { last_batch: quads },
            PendingProjection::Ready | PendingProjection::Missed => PendingProjection::Missed,
        };
        self.pending.append(&mut pages);
        self.quads += quads;
        self.submitted += quads as u64;
        if exclusive || self.quads >= self.limit {
            self.flush()?;
        }
        ControlFlow::Continue(())
    }
}

impl BatchedRenderer<'_, '_> {
    /// Whole pages and fragments awaiting the next draw, in submission order.
    pub fn pending_pages(&self) -> &[MeshPage] {
        &self.pending
    }

    fn would_overflow(&self, quads: usize) -> bool {
        !self.pending.is_empty() && quads > self.limit - self.quads
    }

    fn flush(&mut self) -> ControlFlow<RenderError> {
        let start = timer();
        if !matches!(self.projection, PendingProjection::Ready) {
            self.renderer.project_pages(&self.pending);
        }
        if let Err(error) = self.renderer.draw_projected() {
            return ControlFlow::Break(error);
        }
        self.draw_time += ResolveTiming::elapsed(start);
        self.pending.clear();
        self.quads = 0;
        self.projection = PendingProjection::Untried { last_batch: 0 };
        ControlFlow::Continue(())
    }

    /// Flush the last draw and return submitted faces and exclusive draw time.
    pub fn finish(mut self) -> Result<(u64, Duration), RenderError> {
        if !self.pending.is_empty()
            && let ControlFlow::Break(error) = self.flush()
        {
            return Err(error);
        }
        Ok((self.submitted, self.draw_time))
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[test]
fn failed_prepared_draw_stops_the_stream_before_reporting_the_next_batch() {
    use super::{RenderOptions, Scene, TranslucentStore, TranslucentWriter};
    use blockscope_mesh::{ColorBlockCatalog, MeshStream};
    use blockscope_scene::{BlockStateKey, PackedIndices, Region};

    // One glass cube per page: the first two groups each have 32 * 6 faces.
    let cells: Vec<_> = (0..65 * 16).map(|i| u32::from(i % 16 == 0)).collect();
    let region = Region {
        name: "glass".into(),
        origin: [0; 3],
        size: [65 * 16, 1, 1],
        data_version: 3700,
        palette: vec![
            BlockStateKey::simple("minecraft:air"),
            BlockStateKey::simple("minecraft:red_stained_glass"),
        ],
        states: PackedIndices::from_values(1, &cells).unwrap(),
        block_entities: vec![],
        entities: vec![],
        pending_block_tick_count: 0,
        pending_fluid_tick_count: 0,
    };
    let catalog = ColorBlockCatalog::default().snapshot(region.palette.iter().cloned());
    let scene = Scene::new(Default::default(), vec![region], vec![]).unwrap();
    let options = RenderOptions {
        width: 1024,
        height: 256,
        supersample: 1,
        threads: 2,
        ..Default::default()
    };
    let mut renderer = StreamingRenderer::new(&scene, &options, None).unwrap();
    // An empty bucket grid fails synchronously on the first spill, never on projection.
    let store = TranslucentStore::new(0, 0, 1, 8, &renderer.camera);
    renderer.translucent = TranslucentWriter::new(store, 1);
    let mut sink = renderer.batched(256);
    let progress = std::sync::Mutex::new(Vec::new());
    let flow = MeshStream {
        scene: &scene,
        limits: &Default::default(),
        threads: 2,
        options: Default::default(),
        progress: Some(&|done, total| progress.lock().unwrap().push((done, total))),
    }
    .try_stream_to(&catalog, Some(&|_| true), &mut sink)
    .unwrap();
    let error = flow.break_value().expect("spill failure must stop meshing");
    assert_eq!(error.code, crate::RenderErrorCode::TempStorageFailed);
    assert!(
        matches!(sink.projection, PendingProjection::Ready),
        "the failed draw must use the prepared batch"
    );
    assert_eq!(progress.into_inner().unwrap(), [(0, 65), (32, 65)]);
}

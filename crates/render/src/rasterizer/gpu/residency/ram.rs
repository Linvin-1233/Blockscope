use super::*;
use std::time::Duration;

pub(super) struct RamGeometry {
    origins: Arc<Vec<[i32; 3]>>,
    records: Vec<HostGeometry>,
    pub(super) bytes: u64,
    limit: u64,
    worker: Option<worker::GeometryWorker>,
    // Last frame's proven occlusions guide cache admission only. Drawing
    // always tests the new camera, including pages missing from the cache.
    pub(super) cold: BTreeSet<[i32; 3]>,
}

impl RamGeometry {
    pub(super) fn get(&self, origin: &[i32; 3]) -> Option<&HostGeometry> {
        self.origins
            .binary_search(origin)
            .ok()
            .and_then(|i| self.records.get(i))
    }

    pub(super) fn len(&self) -> usize {
        self.records.len()
    }

    pub(super) fn page(&self, index: usize) -> stream::HostPage<'_> {
        (self.origins[index], &self.records[index])
    }

    pub(super) fn total_bytes(&self) -> u64 {
        self.worker.as_ref().map_or(self.bytes, |w| w.total_bytes())
    }
}

pub(super) struct HostGeometry {
    pub(super) records: Arc<PageRecords>,
    pub(super) min: [f32; 3],
    pub(super) max: [f32; 3],
}

// Hand work to the single dictionary encoder in page order. A rendezvous
// channel limits each lane to one scratch page, including on early return.
pub(super) fn build_pages<T: Send>(
    mesher: &mut GpuPageMesher<'_>,
    origins: &[[i32; 3]],
    threads: u32,
    prepare: impl Fn(blockscope_mesh::MeshPage) -> T + Sync,
    mut accept: impl FnMut(T) -> Result<bool, RenderError>,
) -> Result<(), RenderError> {
    // Bound scratch even for machines with hundreds of logical CPUs.
    let lanes = worker_count(threads, origins.len().min(6)) - 1;
    if lanes == 0 {
        for &origin in origins {
            if !accept(prepare(mesher.build_page(origin)?))? {
                break;
            }
        }
        return Ok(());
    }
    std::thread::scope(|scope| {
        let mut receivers = Vec::with_capacity(lanes);
        for lane in 0..lanes {
            let (send, receive) = std::sync::mpsc::sync_channel(0);
            let mut worker = mesher.clone();
            let prepare = &prepare;
            std::thread::Builder::new()
                .name(format!("blockscope page {lane}"))
                .spawn_scoped(scope, move || {
                    for &origin in origins.iter().skip(lane).step_by(lanes) {
                        if send.send(worker.build_page(origin).map(prepare)).is_err() {
                            break;
                        }
                    }
                })
                .map_err(|e| RenderError::unavailable(format!("cannot start page builder: {e}")))?;
            receivers.push(receive);
        }
        // Dropping all receivers on interruption also wakes blocked producers.
        for index in 0..origins.len() {
            let page = receivers[index % lanes]
                .recv()
                .map_err(|_| RenderError::invalid("page builder stopped"))??;
            if !accept(page)? {
                break;
            }
        }
        Ok(())
    })
}

impl HostGeometry {
    pub(super) fn encode(
        page: blockscope_mesh::MeshPage,
        options: &RenderOptions,
        frame_origin: [i32; 3],
    ) -> Self {
        let mut records = encode_page(&page, options, frame_origin, SLOT_QUADS);
        for layer in [&mut records.opaque, &mut records.translucent] {
            layer.compact.shrink_to_fit();
            if let super::super::indexed::Fallback::Full(records) = &mut layer.fallback {
                records.shrink_to_fit();
            }
        }
        let mut min = [f32::INFINITY; 3];
        let mut max = [f32::NEG_INFINITY; 3];
        for quad in &page.quads {
            for point in page.quad_positions(quad) {
                for a in 0..3 {
                    min[a] = min[a].min(point[a]);
                    max[a] = max[a].max(point[a]);
                }
            }
        }
        Self {
            records: Arc::new(records),
            min,
            max,
        }
    }

    pub(super) fn bytes(&self) -> u64 {
        let mut bytes = (size_of::<PageRecords>() + 2 * size_of::<usize>()) as u64;
        for layer in [&self.records.opaque, &self.records.translucent] {
            bytes +=
                layer.compact.capacity() as u64 * COMPACT_STRIDE + layer.fallback.capacity_bytes();
        }
        bytes
    }
}

impl PageResidencySession<'static> {
    /// Start a background encoder with bounded meshing lanes sharing immutable tables.
    /// `max_pending_bytes` bounds queued encoded records (at most 256 pages).
    /// Retained, queued and the worker's completed in-flight page share the RAM
    /// budget; transient meshing/encoding scratch is separate. Poll using
    /// `prepare_ram_geometry`, which never waits for unfinished background work.
    pub fn start_ram_geometry_background(
        &mut self,
        max_pending_bytes: u64,
    ) -> Result<(), RenderError> {
        self.start_ram_geometry_background_with_wakeup(max_pending_bytes, || {})
    }

    /// As above, notifying the client after each ready page. The callback runs
    /// on the worker and should only schedule a nonblocking event-loop wakeup.
    pub fn start_ram_geometry_background_with_wakeup(
        &mut self,
        max_pending_bytes: u64,
        wakeup: impl Fn() + Send + 'static,
    ) -> Result<(), RenderError> {
        let ram = self
            .ram
            .as_mut()
            .ok_or_else(|| RenderError::invalid("RAM geometry is not enabled"))?;
        if ram.worker.is_some() || max_pending_bytes == 0 {
            return Err(RenderError::invalid(
                "background worker already started or pending budget is zero",
            ));
        }
        ram.worker = Some(worker::GeometryWorker::start(
            self.mesher.clone(),
            Arc::clone(&ram.origins),
            ram.records.len(),
            self.base_options.clone(),
            self.frame_origin,
            worker::PreparationBudget {
                initial_bytes: ram.bytes,
                total_limit: ram.limit,
                pending_limit: max_pending_bytes,
            },
            Box::new(wakeup),
        )?);
        Ok(())
    }
}

impl std::ops::Deref for HostGeometry {
    type Target = PageRecords;
    fn deref(&self) -> &Self::Target {
        &self.records
    }
}

impl PageResidencySession<'_> {
    /// Use immutable, camera-independent host geometry as the backing store for
    /// this session. Configure once before the first draw. The caller advances
    /// initial construction with `prepare_ram_geometry` between input events.
    pub fn enable_ram_geometry(&mut self, max_host_bytes: u64) -> Result<(), RenderError> {
        if self.page_cull.is_some() || self.ram.is_some() {
            return Err(RenderError::invalid("enable RAM geometry before drawing"));
        }
        let count = self.drawable.len();
        let bytes = count as u64 * (size_of::<[i32; 3]>() + size_of::<HostGeometry>()) as u64;
        if bytes > max_host_bytes {
            return Err(RenderError::too_large(
                "page index exceeds RAM geometry budget",
            ));
        }
        let origins = self
            .drawable
            .iter()
            .copied()
            .map(cull::page_origin)
            .collect();
        let stream = stream::StreamBuffer::new(&self.context, self.max_bytes);
        // Charge the page budget for one window regardless of the configured
        // window count, so a batching experiment cannot change residency.
        self.max_bytes -= stream.budget_bytes();
        self.stream = Some(stream);
        self.ram = Some(RamGeometry {
            origins: Arc::new(origins),
            records: Vec::with_capacity(count),
            bytes,
            limit: max_host_bytes,
            worker: None,
            cold: BTreeSet::new(),
        });
        Ok(())
    }

    /// Advance preparation in deterministic order. Bulk synchronous calls
    /// can build independent pages in parallel. Background mode only consumes
    /// ready results and never waits for unfinished work. A zero duration
    /// handles at most one page.
    /// Returns true once all geometry is available for every subsequent camera.
    pub fn prepare_ram_geometry(&mut self, time_slice: Duration) -> Result<bool, RenderError> {
        let ram = self
            .ram
            .as_mut()
            .ok_or_else(|| RenderError::invalid("RAM geometry is not enabled"))?;
        let start = Instant::now();
        let mut table = self
            .stream
            .as_mut()
            .and_then(|stream| stream.table.as_mut());
        let remaining = &ram.origins[ram.records.len()..];
        let mut accept = |mut geometry: HostGeometry| -> Result<bool, RenderError> {
            // Only the consumer assigns IDs, in page order, before a page
            // can be shared with the GPU cache or used by a preview frame.
            if let Some(table) = table.as_mut() {
                let original = geometry.bytes();
                let page = Arc::get_mut(&mut geometry.records).expect("newly prepared page");
                table.encode_page(page, &self.context.queue);
                if let Some(worker) = &ram.worker {
                    worker.release_bytes(original - geometry.bytes());
                }
            }
            let bytes = geometry.bytes();
            if bytes > ram.limit - ram.bytes {
                return Err(RenderError::too_large(format!(
                    "RAM geometry exceeds {} MiB at page {} of {}",
                    ram.limit >> 20,
                    ram.records.len() + 1,
                    ram.origins.len()
                )));
            }
            ram.bytes += bytes;
            ram.records.push(geometry);
            self.blocked_at = None;
            Ok(start.elapsed() < time_slice)
        };
        if let Some(worker) = &ram.worker {
            while let Some(page) = worker.poll()? {
                if !accept(page)? {
                    break;
                }
            }
        } else {
            // Short interactive slices should not start speculative work or
            // wait for other pages. A zero slice still advances exactly once.
            let threads = if time_slice >= Duration::from_millis(50) {
                self.base_options.threads
            } else {
                1
            };
            build_pages(
                &mut self.mesher,
                remaining,
                threads,
                |page| HostGeometry::encode(page, &self.base_options, self.frame_origin),
                accept,
            )?;
        }
        let complete = ram.records.len() == ram.origins.len();
        if complete
            && !remaining.is_empty()
            && let Some(table) = table
        {
            // Only choose a narrower layout before the first frame and once
            // all future page replacements are known to fit that layout.
            if self.page_cull.is_none() {
                self.fallback_arena.indexed_only = ram.records.iter().all(|page| {
                    [&page.opaque, &page.translucent]
                        .iter()
                        .all(|layer| layer.fallback.is_empty() || layer.fallback.bank().is_some())
                });
            }
            if std::env::var_os("BLOCKSCOPE_RESIDENCY_TRACE").is_some() {
                eprintln!(
                    "dictionary: rows={} bytes={} packed={}",
                    table.rows().len(),
                    ram.bytes,
                    self.fallback_arena.indexed_only
                );
            }
            if self.fallback_arena.indexed_only {
                let ram = self.ram.as_ref().unwrap();
                let table = self.stream.as_ref().unwrap().table.as_ref().unwrap();
                self.visibility = visibility::Visibility::new(self, ram, table)?;
            }
            self.stream
                .as_mut()
                .unwrap()
                .table
                .as_mut()
                .unwrap()
                .finish();
        }
        Ok(complete)
    }

    /// Prepared pages and total pages for initial loading progress.
    pub fn prepared_ram_pages(&self) -> (usize, usize) {
        self.ram
            .as_ref()
            .map_or((0, 0), |ram| (ram.len(), ram.origins.len()))
    }
}

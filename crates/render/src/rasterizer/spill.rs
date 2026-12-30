use super::bin::BinSet;
use super::geometry::bounds;
use super::project::Triangle;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::sync::Mutex;
use std::sync::mpsc::{SyncSender, sync_channel};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
mod rows;
pub(super) use rows::RowSpill;

/// Triangles retained in memory before translucent spill starts.
pub(super) const DEFAULT_TRANSLUCENT_BUDGET: usize = 262_144;

/// Number of projected chunks the writer may queue before the producer waits.
const WRITER_QUEUE: usize = 16;

/// Tiles per bucket edge. A bucket is read and rendered as one bounded batch.
const BUCKET_TILES: u32 = 8;
type BucketCounts = [usize; (BUCKET_TILES * BUCKET_TILES) as usize];
// Pay for the exact tile capacities out of the existing per-bucket buffer.
const WRITE_BUFFER: usize = 64 * 1024 - size_of::<BucketCounts>();
const BLOCK_RECORDS: usize = WRITE_BUFFER / Triangle::RECORD_BYTES;

pub(super) struct TranslucentStore {
    bins: Option<BinSet>,
    references: usize,
    by_row: bool,
    camera: crate::Camera,
    budget: usize,
    tiles_x: u32,
    tiles_y: u32,
    tile_size: u32,
    state: State,
}

enum State {
    Memory(Vec<Triangle>),
    Rows(RowSpill),
    Spilled(SpillStore),
}

impl TranslucentStore {
    pub(super) fn new(
        budget: usize,
        tiles_x: u32,
        tiles_y: u32,
        tile_size: u32,
        camera: &crate::Camera,
    ) -> Self {
        Self {
            bins: None,
            references: 0,
            by_row: false,
            camera: camera.clone(),
            budget,
            tiles_x,
            tiles_y,
            tile_size,
            state: State::Memory(Vec::new()),
        }
    }

    pub(super) fn index_tiles(mut self, width: u32, height: u32, by_row: bool) -> Self {
        self.by_row = by_row;
        self.bins = Some(BinSet::new(width, height, self.tile_size));
        self
    }

    pub(super) fn push_many(&mut self, triangles: Vec<Triangle>) -> io::Result<()> {
        if let Some(memory) = self.prepare(triangles.len())? {
            self.append(memory)?;
        }
        self.append(triangles)
    }

    // Open the shared file synchronously, but allow the writer to drain the
    // previously resident triangles before processing the incoming batch.
    fn prepare(&mut self, incoming: usize) -> io::Result<Option<Vec<Triangle>>> {
        if let State::Memory(memory) = &self.state
            && memory.len() + incoming > self.budget
        {
            if cfg!(target_arch = "wasm32") {
                return Err(io::Error::new(
                    io::ErrorKind::Unsupported,
                    "translucent spill requires a filesystem",
                ));
            }
            let spill = if self.by_row {
                State::Rows(RowSpill::new(self.tiles_y, self.tile_size, self.budget)?)
            } else {
                State::Spilled(SpillStore::new(self.tiles_x, self.tiles_y, self.tile_size)?)
            };
            self.bins = None;
            let State::Memory(memory) = std::mem::replace(&mut self.state, spill) else {
                unreachable!()
            };
            return Ok(Some(memory));
        }
        Ok(None)
    }

    fn append(&mut self, triangles: Vec<Triangle>) -> io::Result<()> {
        match &mut self.state {
            State::Memory(memory) => {
                // Bound tile references while indexing resident records.
                // Deep stacks use the original records directly instead.
                if let Some(bins) = &mut self.bins {
                    for (i, t) in triangles.iter().enumerate() {
                        let bbox = bounds(&t.cpu_geometry(&self.camera).0);
                        self.references += bins.push_bounds(bbox, (memory.len() + i) as u32);
                        if self.references > 4 * 1024 * 1024 {
                            self.bins = None;
                            break;
                        }
                    }
                }
                memory.extend(triangles);
            }
            State::Rows(rows) => rows.append(triangles, &self.camera)?,
            State::Spilled(spill) => {
                for triangle in triangles {
                    spill.push(triangle, &self.camera)?;
                }
            }
        }
        Ok(())
    }

    pub(super) fn finish(self) -> io::Result<TranslucentParts> {
        match self.state {
            State::Memory(triangles) => Ok(TranslucentParts::Memory(triangles)),
            State::Rows(rows) => Ok(TranslucentParts::Rows(rows)),
            State::Spilled(spill) => spill.finish().map(TranslucentParts::Spilled),
        }
    }
}

#[derive(Default)]
pub(super) struct WriterOutput {
    pub(super) bins: Option<BinSet>,
    pub(super) total: Duration,
    pub(super) join: Duration,
    pub(super) flush: Duration,
}

pub(super) enum TranslucentParts {
    Memory(Vec<Triangle>),
    Rows(RowSpill),
    Spilled(SpillReader),
}

/// Create the spill file on the submitting thread. A failure must surface
/// before a later mesh quota error can take precedence.
pub(super) struct TranslucentWriter(Writer);

enum Writer {
    Inline(Option<Box<TranslucentStore>>, bool),
    Failed(io::ErrorKind, String),
    WriteFailed(io::Error),
    Background(BackgroundWriter),
}

impl TranslucentWriter {
    pub(super) fn new(store: TranslucentStore, threads: usize) -> Self {
        Self(Writer::Inline(Some(Box::new(store)), threads > 1))
    }

    pub(super) fn push_many(&mut self, triangles: Vec<Triangle>) -> io::Result<()> {
        match &mut self.0 {
            Writer::Inline(state, background) => {
                let store = state.as_mut().expect("active store");
                let previous = match store.prepare(triangles.len()) {
                    Ok(previous) => previous,
                    Err(error) => {
                        self.0 = Writer::Failed(error.kind(), error.to_string());
                        return Err(error);
                    }
                };
                if *background && let Some(memory) = previous {
                    let writer = BackgroundWriter::new(*state.take().unwrap());
                    writer.push_many(memory);
                    writer.push_many(triangles);
                    self.0 = Writer::Background(writer);
                    return Ok(());
                }
                // Match the background writer: report post-open errors at finish.
                for chunk in previous.into_iter().chain([triangles]) {
                    if let Err(error) = store.append(chunk) {
                        self.0 = Writer::WriteFailed(error);
                        break;
                    }
                }
            }
            Writer::WriteFailed(_) => {}
            Writer::Failed(kind, message) => return Err(io::Error::new(*kind, message.clone())),
            Writer::Background(writer) => writer.push_many(triangles),
        }
        Ok(())
    }

    pub(super) fn finish(self) -> io::Result<(TranslucentParts, WriterOutput)> {
        match self.0 {
            Writer::Inline(state, _) => {
                let mut store = state.expect("active store");
                let bins = store.bins.take();
                Ok((
                    store.finish()?,
                    WriterOutput {
                        bins,
                        ..Default::default()
                    },
                ))
            }
            Writer::WriteFailed(error) => Err(error),
            Writer::Failed(kind, message) => Err(io::Error::new(kind, message)),
            Writer::Background(writer) => writer.finish(),
        }
    }
}

/// Serializes translucent chunks on a worker thread.
///
/// Projection and tile rasterization run on the caller's threads; the writer
/// keeps spill I/O off the critical path.
/// The channel is FIFO, so the per-tile stable sort still sees projection order.
struct BackgroundWriter {
    sender: Option<SyncSender<Vec<Triangle>>>,
    handle: Option<JoinHandle<io::Result<TranslucentStore>>>,
}

impl BackgroundWriter {
    fn new(store: TranslucentStore) -> Self {
        let (sender, receiver) = sync_channel(WRITER_QUEUE);
        let handle = thread::Builder::new()
            .name("translucent-writer".to_string())
            .spawn(move || {
                let mut store = store;
                for triangles in receiver {
                    store.push_many(triangles)?;
                }
                Ok(store)
            })
            .expect("translucent writer thread");
        Self {
            sender: Some(sender),
            handle: Some(handle),
        }
    }

    fn push_many(&self, triangles: Vec<Triangle>) {
        if triangles.is_empty() {
            return;
        }
        // A write failure after opening belongs to finish(), where joining
        // the writer always recovers the original I/O error.
        let _ = self
            .sender
            .as_ref()
            .expect("translucent writer is active")
            .send(triangles);
    }

    fn finish(mut self) -> io::Result<(TranslucentParts, WriterOutput)> {
        let total_started = Instant::now();
        drop(self.sender.take());
        let handle = self.handle.take().expect("translucent writer is active");
        let started = (std::env::var_os("BLOCKSCOPE_STREAM_TIMING").is_some()).then(Instant::now);
        let mut result = match handle.join() {
            Ok(result) => result?,
            Err(_) => return Err(io::Error::other("translucent writer panicked")),
        };
        let join = started.map_or(Duration::ZERO, |started| started.elapsed());
        let flush_started = started.map(|_| Instant::now());
        let bins = result.bins.take();
        let parts = result.finish()?;
        let flush = flush_started.map_or(Duration::ZERO, |started| started.elapsed());
        Ok((
            parts,
            WriterOutput {
                bins,
                total: total_started.elapsed(),
                join,
                flush,
            },
        ))
    }
}

impl Drop for BackgroundWriter {
    fn drop(&mut self) {
        drop(self.sender.take());
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

struct SpillStore {
    file: File,
    position: u64,
    last: Vec<Option<u64>>,
    buffers: Vec<Vec<[u8; Triangle::RECORD_BYTES]>>,
    counts: Vec<BucketCounts>,
    tiles_x: u32,
    tiles_y: u32,
    tile_size: f64,
    bucket_cols: u32,
}

impl SpillStore {
    fn new(tiles_x: u32, tiles_y: u32, tile_size: u32) -> io::Result<Self> {
        if tiles_x == 0 || tiles_y == 0 || tile_size == 0 {
            return Err(invalid("translucent spill has no tiles"));
        }
        let bucket_cols = tiles_x.div_ceil(BUCKET_TILES);
        let bucket_rows = tiles_y.div_ceil(BUCKET_TILES);
        let n = (bucket_cols * bucket_rows) as usize;

        Ok(Self {
            file: tempfile::tempfile()?,
            position: 0,
            last: vec![None; n],
            counts: vec![[0; (BUCKET_TILES * BUCKET_TILES) as usize]; n],
            buffers: vec![Vec::new(); n],
            tiles_x,
            tiles_y,
            tile_size: f64::from(tile_size),
            bucket_cols,
        })
    }

    fn push(&mut self, triangle: Triangle, camera: &crate::Camera) -> io::Result<()> {
        let (points, _) = triangle.cpu_geometry(camera);
        let bbox = bounds(&points);
        let max_tile_x = f64::from(self.tiles_x - 1);
        let max_tile_y = f64::from(self.tiles_y - 1);
        let min_x = (bbox[0] / self.tile_size).floor().clamp(0.0, max_tile_x) as u32;
        let max_x = (bbox[2] / self.tile_size).floor().clamp(0.0, max_tile_x) as u32;
        let min_y = (bbox[1] / self.tile_size).floor().clamp(0.0, max_tile_y) as u32;
        let max_y = (bbox[3] / self.tile_size).floor().clamp(0.0, max_tile_y) as u32;

        // The tile field is local to the bucket, so the reader can scatter
        // directly into pre-sized lists without searching a map per record.
        let mut record = triangle.encode_record(0);
        for tile_y in min_y..=max_y {
            for tile_x in min_x..=max_x {
                let slot = (tile_y % BUCKET_TILES) * BUCKET_TILES + tile_x % BUCKET_TILES;
                let bucket = (tile_y / BUCKET_TILES) * self.bucket_cols + tile_x / BUCKET_TILES;
                record[0..4].copy_from_slice(&slot.to_le_bytes());
                let bucket = bucket as usize;
                let buffer = &mut self.buffers[bucket];
                if buffer.is_empty() {
                    buffer.reserve_exact(BLOCK_RECORDS);
                }
                buffer.push(record);
                self.counts[bucket][slot as usize] += 1;
                if buffer.len() == BLOCK_RECORDS {
                    self.flush(bucket)?;
                }
            }
        }
        Ok(())
    }

    // Only the head of each chain stays in memory. The first block has
    // no link; subsequent blocks point back into the same anonymous file.
    fn flush(&mut self, i: usize) -> io::Result<()> {
        let buffer = &mut self.buffers[i];
        if buffer.is_empty() {
            return Ok(());
        }
        if let Some(prev) = self.last[i].replace(self.position) {
            self.file.write_all(&prev.to_le_bytes())?;
            self.position += 8;
        }
        self.file.write_all(buffer.as_flattened())?;
        self.position += buffer.as_flattened().len() as u64;
        buffer.clear();
        Ok(())
    }

    fn finish(mut self) -> io::Result<SpillReader> {
        for i in 0..self.buffers.len() {
            self.flush(i)?;
        }
        self.file.flush()?;
        Ok(SpillReader {
            file: Mutex::new(self.file),
            last: self.last,
            tiles_x: self.tiles_x,
            counts: self.counts,
        })
    }
}

pub(super) struct SpillReader {
    file: Mutex<File>,
    last: Vec<Option<u64>>,
    tiles_x: u32,
    counts: Vec<BucketCounts>,
}

pub(super) struct SpillBucket {
    pub(super) tiles: Vec<(usize, Vec<Triangle>)>,
    pub(super) bytes: u64,
}

impl SpillReader {
    pub(super) fn buckets_for_rows(&self, rows: std::ops::Range<u32>) -> std::ops::Range<u32> {
        let cols = self.tiles_x.div_ceil(BUCKET_TILES);
        rows.start / BUCKET_TILES * cols..rows.end.div_ceil(BUCKET_TILES) * cols
    }

    pub(super) fn bucket_count(&self) -> u32 {
        self.counts.len() as u32
    }

    /// Read one bucket. Buckets own disjoint tile sets, so independent readers
    /// can render in parallel without changing per-tile order.
    pub(super) fn read_bucket(&self, bucket: u32) -> io::Result<SpillBucket> {
        let Some(counts) = self.counts.get(bucket as usize) else {
            return Err(invalid("translucent spill has an invalid bucket"));
        };
        let mut remaining = counts.iter().sum::<usize>();
        let mut bytes = remaining as u64 * Triangle::RECORD_BYTES as u64;
        let mut offset = self.last[bucket as usize].unwrap_or(0);

        let mut bins = counts.map(Vec::with_capacity);
        let mut buffer = vec![[0u8; Triangle::RECORD_BYTES]; BLOCK_RECORDS.min(remaining)];
        while remaining != 0 {
            let count = (remaining - 1) % BLOCK_RECORDS + 1;
            let batch = &mut buffer[..count];
            let mut file = self.file.lock().expect("spill file mutex poisoned");
            file.seek(SeekFrom::Start(offset))?;
            if count < remaining {
                let mut link = [0; 8];
                file.read_exact(&mut link)?;
                offset = u64::from_le_bytes(link);
                bytes += 8;
            }
            file.read_exact(batch.as_flattened_mut())?;
            drop(file);
            for record in batch.iter().rev() {
                let (slot, triangle) = Triangle::decode_record(record);
                let slot = slot as usize;
                if slot >= bins.len() || bins[slot].len() == counts[slot] {
                    return Err(invalid("translucent spill has an invalid tile"));
                }
                bins[slot].push(triangle);
            }
            remaining -= count;
        }

        let cols = self.tiles_x.div_ceil(BUCKET_TILES);
        let x0 = bucket % cols * BUCKET_TILES;
        let y0 = bucket / cols * BUCKET_TILES;
        let mut tiles = Vec::with_capacity(counts.iter().filter(|&&n| n != 0).count());
        for (slot, mut triangles) in bins.into_iter().enumerate() {
            if !triangles.is_empty() {
                triangles.reverse();
                let x = x0 + slot as u32 % BUCKET_TILES;
                let y = y0 + slot as u32 / BUCKET_TILES;
                tiles.push(((y * self.tiles_x + x) as usize, triangles));
            }
        }
        Ok(SpillBucket { tiles, bytes })
    }
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

#[cfg(test)]
mod tests {
    use super::*;
    use blockscope_scene::Bounds;

    #[test]
    fn every_worker_count_reports_the_first_spill_error_at_submission() {
        let camera = crate::Camera::new(
            &Bounds {
                min: [0; 3],
                max_exclusive: [1; 3],
            },
            &Default::default(),
        )
        .unwrap();
        // A zero-width tile grid cannot allocate spill buckets. Accept one
        // triangle before forcing the spill, as with a bare WASM budget error.
        for workers in [1, 6] {
            let store = TranslucentStore::new(1, 0, 1, 8, &camera);
            let mut writer = TranslucentWriter::new(store, workers);
            writer.push_many(vec![Triangle::for_test(1.0)]).unwrap();
            let first = writer.push_many(vec![Triangle::for_test(1.0)]).unwrap_err();
            let retry = writer.push_many(Vec::new());
            let finish = writer
                .finish()
                .err()
                .expect("failed writer returned a successful finish");
            assert_eq!(finish.kind(), first.kind());
            assert_eq!(finish.to_string(), first.to_string());
            let retry = retry.unwrap_err();
            assert_eq!(retry.kind(), first.kind());
            assert_eq!(retry.to_string(), first.to_string());
        }
    }

    #[test]
    fn interleaved_partial_buckets_preserve_equal_depth_order_across_reads() {
        let camera = crate::Camera::new(
            &Bounds {
                min: [0; 3],
                max_exclusive: [1; 3],
            },
            &Default::default(),
        )
        .unwrap();
        let mut spill = SpillStore::new(6, 6, 8).unwrap();
        for i in 0..1024u32 {
            let mut triangle = Triangle::for_test(1.0);
            triangle.points = [[31., 31., 1.], [42., 31., 1.], [31., 42., 1.]];
            triangle.color = i.to_le_bytes();
            spill.push(triangle, &camera).unwrap();
        }
        let reader = spill.finish().unwrap();
        let mut indices = Vec::new();
        for bucket in reader.buckets_for_rows(3..6) {
            for (index, triangles) in reader.read_bucket(bucket).unwrap().tiles {
                indices.push(index);
                assert!(
                    triangles
                        .iter()
                        .map(|t| u32::from_le_bytes(t.color))
                        .eq(0..1024u32)
                );
            }
        }
        indices.sort_unstable();
        assert_eq!(indices, [21, 22, 23, 27, 28, 29, 33, 34, 35]);
    }
}

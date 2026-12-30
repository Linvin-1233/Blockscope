use super::geometry::bounds;
use super::project::Triangle;
use std::fs::File;
use std::io::{self, BufWriter, Read, Write};
use std::path::PathBuf;
use std::sync::mpsc::{SyncSender, sync_channel};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

/// Triangles retained in memory before translucent spill starts.
pub(super) const DEFAULT_TRANSLUCENT_BUDGET: usize = 262_144;

/// Number of projected chunks the writer may queue before the producer waits.
const WRITER_QUEUE: usize = 16;

/// Tiles per bucket edge. A bucket is read and rendered as one bounded batch.
const BUCKET_TILES: u32 = 8;
type BucketCounts = [usize; (BUCKET_TILES * BUCKET_TILES) as usize];
// Pay for the exact tile capacities out of the existing per-bucket buffer.
const WRITE_BUFFER: usize = 64 * 1024 - size_of::<BucketCounts>();
const READ_RECORDS: usize = 64 * 1024 / Triangle::RECORD_BYTES;

pub(super) struct TranslucentStore {
    deep_size: Option<[u32; 2]>,
    camera: crate::Camera,
    budget: usize,
    tiles_x: u32,
    tiles_y: u32,
    tile_size: u32,
    state: State,
}

enum State {
    Memory(Vec<Triangle>),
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
            deep_size: None,
            camera: camera.clone(),
            budget,
            tiles_x,
            tiles_y,
            tile_size,
            state: State::Memory(Vec::new()),
        }
    }

    pub(super) fn allow_deep(&mut self, width: u32, height: u32) {
        self.deep_size = Some([width, height]);
    }

    pub(super) fn push_many(&mut self, triangles: Vec<Triangle>) -> io::Result<()> {
        // On the first overflow only, prefer one bounded copy of broad
        // triangles to a record in every overlapping tile. Explicit budgets
        // and banded renders never opt in.
        if let State::Memory(memory) = &self.state
            && memory.len() + triangles.len() > self.budget
            && let Some(size) = self.deep_size.take()
            // Sample a fixed submission prefix, independent of worker chunks.
            && super::stream::deep::overlaps(memory, &triangles, size, &self.camera)
        {
            self.budget = super::stream::deep::MAX_TRIANGLES;
        }
        #[cfg(target_arch = "wasm32")]
        if let State::Memory(memory) = &self.state
            && memory.len() + triangles.len() > self.budget
        {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "translucent spill requires a filesystem",
            ));
        }
        match &mut self.state {
            State::Memory(memory) if memory.len() + triangles.len() <= self.budget => {
                memory.extend(triangles);
                Ok(())
            }
            State::Memory(_) => {
                let mut spill = SpillStore::new(self.tiles_x, self.tiles_y, self.tile_size)?;
                let State::Memory(mut memory) =
                    std::mem::replace(&mut self.state, State::Memory(Vec::new()))
                else {
                    unreachable!("state is memory");
                };
                for triangle in memory.drain(..) {
                    spill.push(triangle, &self.camera)?;
                }
                for triangle in triangles {
                    spill.push(triangle, &self.camera)?;
                }
                self.state = State::Spilled(spill);
                Ok(())
            }
            State::Spilled(spill) => {
                for triangle in triangles {
                    spill.push(triangle, &self.camera)?;
                }
                Ok(())
            }
        }
    }

    pub(super) fn finish(self) -> io::Result<TranslucentParts> {
        match self.state {
            State::Memory(triangles) => Ok(TranslucentParts::Memory(triangles)),
            State::Spilled(spill) => spill.finish().map(TranslucentParts::Spilled),
        }
    }
}

#[derive(Default)]
pub(super) struct WriterTiming {
    pub(super) total: Duration,
    pub(super) join: Duration,
    pub(super) flush: Duration,
}

pub(super) enum TranslucentParts {
    Memory(Vec<Triangle>),
    Spilled(SpillReader),
}

/// Accepts translucent chunks in projection order. Single-worker rendering
/// writes inline, including bare WASM where threads cannot be spawned.
pub(super) struct TranslucentWriter(Writer);

enum Writer {
    Inline(Result<Box<TranslucentStore>, (io::ErrorKind, String)>),
    Background(BackgroundWriter),
}

impl TranslucentWriter {
    pub(super) fn new(store: TranslucentStore, threads: usize) -> Self {
        if threads == 1 {
            Self(Writer::Inline(Ok(Box::new(store))))
        } else {
            Self(Writer::Background(BackgroundWriter::new(store)))
        }
    }

    pub(super) fn push_many(&mut self, triangles: Vec<Triangle>) -> io::Result<()> {
        match &mut self.0 {
            Writer::Inline(state) => {
                let result = match state {
                    Ok(store) => store.push_many(triangles),
                    Err((kind, message)) => return Err(io::Error::new(*kind, message.clone())),
                };
                if let Err(error) = &result {
                    // A failed spill must prevent both further writes and a partial finish.
                    *state = Err((error.kind(), error.to_string()));
                }
                result
            }
            Writer::Background(writer) => writer.push_many(triangles),
        }
    }

    pub(super) fn finish(self) -> io::Result<(TranslucentParts, WriterTiming)> {
        match self.0 {
            Writer::Inline(state) => {
                let store = state.map_err(|(kind, message)| io::Error::new(kind, message))?;
                Ok((store.finish()?, WriterTiming::default()))
            }
            Writer::Background(writer) => writer.finish(),
        }
    }
}

/// Serializes translucent chunks on a worker thread.
///
/// Projection and tile rasterization run on the caller's threads; the writer
/// keeps the spill I/O and the in-memory triangle growth off the critical path.
/// The channel is FIFO, so the per-tile stable sort still sees projection order.
struct BackgroundWriter {
    sender: Option<SyncSender<Vec<Triangle>>>,
    handle: Option<JoinHandle<io::Result<TranslucentStore>>>,
    error: Arc<Mutex<Option<(io::ErrorKind, String)>>>,
}

impl BackgroundWriter {
    fn new(store: TranslucentStore) -> Self {
        let (sender, receiver) = sync_channel(WRITER_QUEUE);
        let error = Arc::new(Mutex::new(None));
        let writer_error = Arc::clone(&error);
        let handle = thread::Builder::new()
            .name("translucent-writer".to_string())
            .spawn(move || {
                let mut store = store;
                for triangles in receiver {
                    if let Err(error) = store.push_many(triangles) {
                        *writer_error.lock().expect("writer error mutex") =
                            Some((error.kind(), error.to_string()));
                        return Err(error);
                    }
                }
                Ok(store)
            })
            .expect("translucent writer thread");
        Self {
            sender: Some(sender),
            handle: Some(handle),
            error,
        }
    }

    fn push_many(&self, triangles: Vec<Triangle>) -> io::Result<()> {
        if triangles.is_empty() {
            return Ok(());
        }
        match self
            .sender
            .as_ref()
            .expect("translucent writer is active")
            .send(triangles)
        {
            Ok(()) => Ok(()),
            Err(_) => {
                let stored = self.error.lock().expect("writer error mutex").take();
                Err(match stored {
                    Some((kind, message)) => io::Error::new(kind, message),
                    None => io::Error::other("translucent writer stopped"),
                })
            }
        }
    }

    fn finish(mut self) -> io::Result<(TranslucentParts, WriterTiming)> {
        let total_started = Instant::now();
        drop(self.sender.take());
        let handle = self.handle.take().expect("translucent writer is active");
        let started = (std::env::var_os("BLOCKSCOPE_STREAM_TIMING").is_some()).then(Instant::now);
        let result = match handle.join() {
            Ok(result) => result?,
            Err(_) => return Err(io::Error::other("translucent writer panicked")),
        };
        let join = started.map_or(Duration::ZERO, |started| started.elapsed());
        let flush_started = started.map(|_| Instant::now());
        let parts = result.finish()?;
        let flush = flush_started.map_or(Duration::ZERO, |started| started.elapsed());
        Ok((
            parts,
            WriterTiming {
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
    dir: tempfile::TempDir,
    writers: Vec<BufWriter<File>>,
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
        let dir = tempfile::TempDir::new()?;
        let bucket_cols = tiles_x.div_ceil(BUCKET_TILES);
        let bucket_rows = tiles_y.div_ceil(BUCKET_TILES);
        let mut writers = Vec::with_capacity((bucket_cols * bucket_rows) as usize);
        for index in 0..bucket_cols * bucket_rows {
            let path = dir.path().join(format!("bucket-{index}.bin"));
            let file = File::create(path)?;
            writers.push(BufWriter::with_capacity(WRITE_BUFFER, file));
        }

        Ok(Self {
            dir,
            counts: vec![[0; (BUCKET_TILES * BUCKET_TILES) as usize]; writers.len()],
            writers,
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
                self.writers[bucket as usize].write_all(&record)?;
                self.counts[bucket as usize][slot as usize] += 1;
            }
        }
        Ok(())
    }

    fn finish(self) -> io::Result<SpillReader> {
        let Self {
            dir,
            mut writers,
            counts,
            tiles_x,
            ..
        } = self;
        for writer in &mut writers {
            writer.flush()?;
        }
        drop(writers);

        Ok(SpillReader {
            dir,
            tiles_x,
            counts,
        })
    }
}

pub(super) struct SpillReader {
    dir: tempfile::TempDir,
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
        let path: PathBuf = self.dir.path().join(format!("bucket-{bucket}.bin"));
        let mut file = File::open(path)?;
        let bytes = file.metadata()?.len();
        let mut remaining = counts.iter().sum::<usize>();
        if bytes != remaining as u64 * Triangle::RECORD_BYTES as u64 {
            return Err(invalid("translucent spill has a truncated record"));
        }

        let mut bins = counts.map(Vec::with_capacity);
        let mut buffer = vec![[0u8; Triangle::RECORD_BYTES]; READ_RECORDS.min(remaining)];
        while remaining != 0 {
            let count = remaining.min(buffer.len());
            let batch = &mut buffer[..count];
            file.read_exact(batch.as_flattened_mut())?;
            for record in batch {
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
        for (slot, triangles) in bins.into_iter().enumerate() {
            if !triangles.is_empty() {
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
    fn inline_writer_repeats_the_first_spill_error() {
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
        let store = TranslucentStore::new(1, 0, 1, 8, &camera);
        let mut writer = TranslucentWriter::new(store, 1);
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

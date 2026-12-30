use super::*;
use std::ops::Range;

const BATCH: usize = 4096;

// One record per submission. The two tile rows fit in the original slot
// field because deep rendering is limited to 16384 samples per axis.
pub(in crate::rasterizer) struct RowSpill {
    file: io::BufWriter<File>,
    starts: Vec<usize>,
    ends: Vec<usize>,
    deep_end: Vec<usize>,
    // Conservative tile-row ranges for skipping unrelated batches on replay.
    spans: Vec<(u32, u32)>,
    count: usize,
    size: u32,
    budget: usize,
}

impl RowSpill {
    pub(super) fn new(rows: u32, size: u32, budget: usize) -> io::Result<Self> {
        Ok(Self {
            file: io::BufWriter::with_capacity(256 * 1024, tempfile::tempfile()?),
            starts: vec![0; rows as usize],
            ends: vec![0; rows as usize],
            deep_end: vec![0; rows as usize],
            spans: Vec::new(),
            count: 0,
            size,
            budget,
        })
    }

    pub(super) fn append(
        &mut self,
        triangles: Vec<Triangle>,
        camera: &crate::Camera,
    ) -> io::Result<()> {
        let last = self.starts.len() as u32 - 1;
        for t in triangles {
            let [_, y, _, v] = bounds(&t.cpu_geometry(camera).0);
            let row = |p: f64| ((p / f64::from(self.size)) as u32).min(last);
            let (lo, hi) = (row(y), row(v));
            self.starts[lo as usize] += 1;
            self.ends[hi as usize] += 1;
            // A single broad non-display face selects the deep resolver.
            // Remember its exclusive end so we never build a tile index
            // just to discard it when the last records reach the window.
            // Unit faces up to half a tile still have cheap tile lists.
            // Keep the reference cap in render_rows for unusually dense windows.
            if !t.sampling.filtered() && (t.large || camera.scale() > f64::from(self.size) * 0.5) {
                let end = &mut self.deep_end[lo as usize];
                *end = (*end).max(hi as usize + 1);
            }
            self.file.write_all(&t.encode_record(lo | hi << 16))?;
            if self.count.is_multiple_of(BATCH) {
                self.spans.push((lo, hi));
            } else {
                let span = self.spans.last_mut().unwrap();
                span.0 = span.0.min(lo);
                span.1 = span.1.max(hi);
            }
            self.count += 1;
        }
        Ok(())
    }

    pub(in crate::rasterizer) fn bytes(&self) -> u64 {
        self.count as u64 * Triangle::RECORD_BYTES as u64
    }

    pub(in crate::rasterizer) fn can_bin(&self, rows: &Range<usize>) -> bool {
        self.deep_end[..rows.end]
            .iter()
            .all(|&end| end <= rows.start)
    }

    // A triangle entering above this window still counts until its final
    // row. Extend the window by charging only newly entering triangles.
    pub(in crate::rasterizer) fn windows(&self) -> Vec<(Range<usize>, Option<usize>)> {
        let mut windows = Vec::new();
        let mut active = 0;
        let mut start = 0;
        while start < self.starts.len() {
            active += self.starts[start];
            let mut end = start + 1;
            while end < self.starts.len() && active + self.starts[end] <= self.budget {
                active += self.starts[end];
                end += 1;
            }
            windows.push((start..end, (active <= self.budget).then_some(active)));
            active -= self.ends[start..end].iter().sum::<usize>();
            start = end;
        }
        windows
    }

    pub(in crate::rasterizer) fn replay(
        &mut self,
        rows: Range<usize>,
        mut emit: impl FnMut(Triangle),
    ) -> io::Result<()> {
        self.file.rewind()?;
        let mut buffer = vec![[0; Triangle::RECORD_BYTES]; BATCH];
        let mut next = 0;
        for (i, &(lo, hi)) in self.spans.iter().enumerate() {
            if lo as usize >= rows.end || (hi as usize) < rows.start {
                continue;
            }
            if i != next {
                self.file.get_mut().seek(SeekFrom::Start(
                    (i * BATCH) as u64 * Triangle::RECORD_BYTES as u64,
                ))?;
            }
            next = i + 1;
            let n = (self.count - i * BATCH).min(BATCH);
            let batch = &mut buffer[..n];
            self.file.get_mut().read_exact(batch.as_flattened_mut())?;
            for record in batch {
                let span = u32::from_le_bytes(record[..4].try_into().unwrap());
                if ((span & 0xffff) as usize) < rows.end && (span >> 16) as usize >= rows.start {
                    emit(Triangle::decode_record(record).1);
                }
            }
        }
        Ok(())
    }
}

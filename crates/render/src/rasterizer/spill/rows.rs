use super::*;
use std::ops::Range;

// One record per submission. The two tile rows fit in the original slot
// field because deep rendering is limited to 16384 samples per axis.
pub(in crate::rasterizer) struct RowSpill {
    file: io::BufWriter<File>,
    starts: Vec<usize>,
    ends: Vec<usize>,
    size: u32,
    budget: usize,
}

impl RowSpill {
    pub(super) fn new(rows: u32, size: u32, budget: usize) -> io::Result<Self> {
        Ok(Self {
            file: io::BufWriter::with_capacity(256 * 1024, tempfile::tempfile()?),
            starts: vec![0; rows as usize],
            ends: vec![0; rows as usize],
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
            self.file.write_all(&t.encode_record(lo | hi << 16))?;
        }
        Ok(())
    }

    pub(in crate::rasterizer) fn bytes(&self) -> u64 {
        self.starts.iter().sum::<usize>() as u64 * Triangle::RECORD_BYTES as u64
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
        let mut remaining = self.starts.iter().sum::<usize>();
        let mut buffer = vec![[0; Triangle::RECORD_BYTES]; 4096];
        while remaining != 0 {
            let n = remaining.min(buffer.len());
            let batch = &mut buffer[..n];
            self.file.get_mut().read_exact(batch.as_flattened_mut())?;
            for record in batch {
                let (span, triangle) = Triangle::decode_record(record);
                if ((span & 0xffff) as usize) < rows.end && (span >> 16) as usize >= rows.start {
                    emit(triangle);
                }
            }
            remaining -= n;
        }
        Ok(())
    }
}

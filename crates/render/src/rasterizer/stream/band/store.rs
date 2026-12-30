use super::*;
use crate::rasterizer::project::{QuadPoint, QuadRender};
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Write};

#[derive(Default)]
struct Run {
    bytes: Vec<u8>,
    written: u64,
}

/// Each band owns a submission-order stream. Only the run being flushed or
/// replayed needs an open handle, even when the caller requests one-row bands.
pub(super) struct Store {
    runs: Vec<Run>,
    directory: Option<tempfile::TempDir>,
    precision: RenderPrecision,
    limit: usize,
    pub(super) disk_bytes: u64,
    pub(super) records: u64,
}

impl Store {
    pub(super) fn new(count: usize, precision: RenderPrecision, budget: usize) -> Self {
        Self {
            runs: (0..count).map(|_| Run::default()).collect(),
            directory: None,
            precision,
            limit: budget / count,
            disk_bytes: 0,
            records: 0,
        }
    }
    pub(super) fn capacity(&self) -> usize {
        self.runs.iter().map(|run| run.bytes.capacity()).sum()
    }
    fn stride(&self) -> usize {
        match self.precision {
            RenderPrecision::Exact => 127,
            RenderPrecision::Fast => 79,
        }
    }
    pub(super) fn push<P: QuadPoint>(
        &mut self,
        bands: Range<usize>,
        quad: &QuadRender<P>,
    ) -> io::Result<()> {
        let mut record = [0u8; 127];
        let stride = self.stride();
        let mut cursor = &mut record[..stride];
        for point in quad.points {
            for x in point.to_f64() {
                match self.precision {
                    RenderPrecision::Exact => cursor.write_all(&x.to_le_bytes())?,
                    RenderPrecision::Fast => cursor.write_all(&(x as f32).to_le_bytes())?,
                }
            }
        }
        cursor.write_all(&quad.color)?;
        cursor.write_all(&quad.shade.to_le_bytes())?;
        cursor.write_all(&quad.ao)?;
        for uv in quad.uvs.into_iter().flatten() {
            cursor.write_all(&uv.to_le_bytes())?;
        }
        cursor.write_all(&quad.texture.to_le_bytes())?;
        // The low bit stores the layer, the next two bits carry the depth plane.
        let flags = (u8::from(quad.scaled_display) << 3) | (quad.plane << 1)
            | u8::from(quad.layer == RenderLayer::Cutout);
        cursor.write_all(&[flags])?;
        debug_assert!(cursor.is_empty());
        for i in bands {
            let run = &mut self.runs[i];
            self.records += 1;
            if run.bytes.len() + stride > self.limit {
                let dir = match &self.directory {
                    Some(dir) => dir,
                    None => self.directory.insert(tempfile::tempdir()?),
                };
                let mut file = OpenOptions::new()
                    .append(true)
                    .create(true)
                    .open(dir.path().join(i.to_string()))?;
                let direct = self.limit < stride;
                let bytes = if direct {
                    &record[..stride]
                } else {
                    &run.bytes
                };
                file.write_all(bytes)?;
                self.disk_bytes += bytes.len() as u64;
                run.written += bytes.len() as u64;
                if direct {
                    continue;
                }
                run.bytes.clear();
            }
            if run.bytes.capacity() - run.bytes.len() < stride {
                let target = run
                    .bytes
                    .capacity()
                    .saturating_mul(2)
                    .max(8192)
                    .min(self.limit);
                run.bytes.reserve_exact(target - run.bytes.len());
            }
            run.bytes.extend_from_slice(&record[..stride]);
        }
        Ok(())
    }
    pub(super) fn replay(
        &mut self,
        i: usize,
        mut consume: impl FnMut(QuadTable),
    ) -> io::Result<()> {
        let stride = self.stride();
        let run = std::mem::take(&mut self.runs[i]);
        if run.written > 0 {
            let path = self.directory.as_ref().unwrap().path().join(i.to_string());
            // Close the reader before removing the band's temporary file.
            {
                let mut reader = File::open(&path)?;
                let mut remaining = run.written;
                if reader.metadata()?.len() != remaining || !remaining.is_multiple_of(stride as u64)
                {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "invalid band record length",
                    ));
                }
                let mut buffer =
                    vec![0; (stride * 4096).min(remaining.min(usize::MAX as u64) as usize)];
                while remaining > 0 {
                    let n = remaining.min(buffer.len() as u64) as usize;
                    reader.read_exact(&mut buffer[..n])?;
                    consume(self.decode(&buffer[..n])?);
                    remaining -= n as u64;
                }
            }
            std::fs::remove_file(path)?;
        }
        for part in run.bytes.chunks(4096 * stride) {
            consume(self.decode(part)?);
        }
        Ok(())
    }
    fn decode(&self, bytes: &[u8]) -> io::Result<QuadTable> {
        let records = bytes.chunks_exact(self.stride());
        match self.precision {
            RenderPrecision::Exact => Ok(QuadTable::Exact(
                records
                    .map(|r| decode(r, |r| f64::from_le_bytes(take(r))))
                    .collect::<io::Result<_>>()?,
            )),
            RenderPrecision::Fast => Ok(QuadTable::Fast(
                records
                    .map(|r| decode(r, |r| f32::from_le_bytes(take(r))))
                    .collect::<io::Result<_>>()?,
            )),
        }
    }
}

// Called only on complete, fixed-stride records.
fn take<const N: usize>(bytes: &mut &[u8]) -> [u8; N] {
    let (field, tail) = bytes
        .split_first_chunk::<N>()
        .expect("fixed-size quad field");
    *bytes = tail;
    *field
}

fn decode<T>(mut r: &[u8], value: impl Fn(&mut &[u8]) -> T) -> io::Result<QuadRender<[T; 3]>> {
    let points = std::array::from_fn(|_| std::array::from_fn(|_| value(&mut r)));
    let color = take(&mut r);
    let shade = f32::from_le_bytes(take(&mut r));
    let ao = take(&mut r);
    let uvs = std::array::from_fn(|_| std::array::from_fn(|_| i16::from_le_bytes(take(&mut r))));
    let texture = u16::from_le_bytes(take(&mut r));
    let flags = match r {
        [flags @ 0..=15] => *flags,
        _ => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "invalid band layer",
            ));
        }
    };
    Ok(QuadRender {
        plane: (flags >> 1) & 3,
        scaled_display: flags & 8 != 0,
        layer: if flags & 1 == 0 {
            RenderLayer::Opaque
        } else {
            RenderLayer::Cutout
        },
        points,
        color,
        shade,
        ao,
        uvs,
        texture,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn broken_store_cannot_publish_partial_image() {
        use blockscope_scene::{BlockStateKey, PackedIndices, Region};
        let region = Region {
            name: "one".into(),
            origin: [0; 3],
            size: [1; 3],
            data_version: 3700,
            palette: vec![BlockStateKey::simple("minecraft:stone")],
            states: PackedIndices::from_values(2, &[0]).unwrap(),
            block_entities: vec![],
            entities: vec![],
            pending_block_tick_count: 0,
            pending_fluid_tick_count: 0,
        };
        let scene = Scene::new(Default::default(), vec![region], vec![]).unwrap();
        let opts = RenderOptions {
            width: 64,
            height: 64,
            backend: crate::RenderBackend::Cpu,
            ..Default::default()
        };
        let mesh = blockscope_mesh::build_mesh(
            &scene,
            &blockscope_mesh::ColorBlockCatalog::default(),
            &Default::default(),
        )
        .unwrap();
        let mut raster = BandRenderer::with_budgets(&scene, &opts, None, 64, 0, 100).unwrap();
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("0")).unwrap();
        raster.geometry.directory = Some(dir);
        let failure = raster.render_pages(&mesh.pages).unwrap_err();
        assert_eq!(raster.render_pages(&[]), Err(failure.clone()));
        let sink = Rows::new(raster.layout, |_: &[u8]| panic!("must not emit rows"));
        assert_eq!(raster.finish(sink).err(), Some(failure));
    }

    #[test]
    fn ordered_replay_in_memory_and_on_disk() {
        for precision in [RenderPrecision::Fast, RenderPrecision::Exact] {
            for budget in [1, 100_000] {
                let mut store = Store::new(3, precision, budget);
                for n in 0..9 {
                    let p = f64::from(n) + 0.123456789;
                    store
                        .push(
                            1..3,
                            &QuadRender {
                                scaled_display: false,
                                plane: 0,
                                points: [[p, 1., 2.]; 4],
                                color: [n; 4],
                                shade: 0.75,
                                ao: [3; 4],
                                uvs: [[-128, 256]; 4],
                                texture: 257,
                                layer: RenderLayer::Cutout,
                            },
                        )
                        .unwrap();
                }
                assert_eq!(store.disk_bytes > 0, budget == 1);
                assert!(store.capacity() <= budget);
                for i in 0..3 {
                    let mut seen = vec![];
                    store
                        .replay(i, |table| {
                            let check = |color: [u8; 4], p: f64| {
                                assert_eq!(
                                    p,
                                    match precision {
                                        RenderPrecision::Fast =>
                                            f64::from((color[0] as f64 + 0.123456789) as f32),
                                        RenderPrecision::Exact => f64::from(color[0]) + 0.123456789,
                                    }
                                );
                            };
                            match table {
                                QuadTable::Planar(_) => unreachable!("not a band storage format"),
                                QuadTable::Exact(q) => {
                                    for v in q {
                                        check(v.color, v.points[0][0]);
                                        seen.push(v.color[0]);
                                    }
                                }
                                QuadTable::Fast(q) => {
                                    for v in q {
                                        check(v.color, f64::from(v.points[0][0]));
                                        seen.push(v.color[0]);
                                    }
                                }
                            }
                        })
                        .unwrap();
                    if let Some(dir) = &store.directory {
                        assert!(!dir.path().join(i.to_string()).try_exists().unwrap());
                    }
                    assert_eq!(
                        seen,
                        if i == 0 {
                            vec![]
                        } else {
                            (0..9).collect::<Vec<_>>()
                        }
                    );
                }
            }
        }
    }
}

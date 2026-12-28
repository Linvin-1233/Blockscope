//! One immutable source for both admission slots and streamed depth bands.
//! Each record stores a position, an exact style reference and four AO values.
//! The indexed page origin is constant over a layer, so it travels in the job.
use super::super::{RenderError, ResidentPipelines, tiles};
use super::{Batch, Grid, Input, PageResidencySession, RamGeometry, indexed, instance};
use crate::rasterizer::gpu::residency_encode::LayerRecords;
use std::collections::HashMap;
use wgpu::util::DeviceExt;

type Row = [u32; 4];
const CHUNK: usize = 1 << 20;

// Only the filter needs bounds. The vertex pipeline still reads the original
// corner tuples from the indexed table. Two vec4s per style follow the bounds.
pub(super) struct Palette {
    pub(super) rows: Vec<Row>,
    slots: Vec<u32>,
    overflow: HashMap<[Row; 2], u32>,
    limit: usize,
}

impl Palette {
    pub(super) fn new(rows: &[Row], extra: usize) -> Self {
        let limit = (rows.len() + extra).min(1 << 24);
        Self {
            rows: rows
                .iter()
                .map(|row| {
                    let [a, b, c, d] = row.map(f32::from_bits);
                    let min = a.min(b).min(c.min(d));
                    let max = a.max(b).max(c.max(d));
                    [min.to_bits(), max.to_bits(), 0, 0]
                })
                .collect(),
            slots: vec![0; extra.clamp(64, 1 << 20).next_power_of_two()],
            overflow: HashMap::new(),
            limit,
        }
    }

    #[inline]
    fn intern(&mut self, a: Row, b: Row) -> Option<u32> {
        let h = a[0].wrapping_mul(0x9e3779b1)
            ^ a[1].rotate_left(11)
            ^ a[2].rotate_left(19)
            ^ a[3]
            ^ b[0].rotate_left(7)
            ^ b[1].rotate_right(5);
        let h = (h ^ (h >> 16)).wrapping_mul(0x85ebca6b);
        let start = (h ^ (h >> 13)) as usize;
        let mask = self.slots.len() - 1;
        let mut free = None;
        for i in 0..64 {
            let slot = (start + i) & mask;
            let index = self.slots[slot];
            if index == 0 {
                free = Some(slot);
                break;
            }
            let at = (index - 1) as usize;
            if self.rows[at] == a && self.rows[at + 1] == b {
                return Some(at as u32);
            }
        }
        // A second coordinate bank can create long clusters even when the
        // style buffer has ample space. Never evict the entire scene because
        // a CPU probe ran out. Slots are insert-only, so a spill stays a spill.
        let slot = match free {
            Some(i) => &mut self.slots[i],
            None => self.overflow.entry([a, b]).or_default(),
        };
        if *slot == 0 {
            let index = self.rows.len();
            if index + 2 > self.limit {
                return None;
            }
            self.rows.extend([a, b]);
            *slot = index as u32 + 1;
        }
        Some(*slot - 1)
    }

    #[inline]
    pub(super) fn compact(&mut self, record: [u32; 8]) -> Option<[u32; 2]> {
        let [xy, z, uv, span, size, color, ao, flags] = record;
        if ao & 0xfcfcfcfc != 0 {
            return None;
        }
        // Ten signed bits cover a complete page plus model overhang. Reject
        // an outlier rather than quantizing or wrapping a coordinate.
        let x = xy as i16 as i32;
        let y = (xy as i32) >> 16;
        let z = z as i16 as i32;
        if ((x + 512) | (y + 512) | (z + 512)) as u32 > 1023 {
            return None;
        }
        let xyz = (xy & 1023) | (((xy >> 16) & 1023) << 10) | ((z as u32 & 1023) << 20);
        let ao = (ao & 3) | ((ao >> 6) & 12) | ((ao >> 12) & 48) | ((ao >> 18) & 192);
        let style = self.intern([0, size, flags, color], [uv, span, 0, 0])?;
        Some([xyz, style | (ao << 24)])
    }

    #[inline]
    pub(super) fn indexed(&mut self, record: [u32; 6], bank: u8) -> Option<[u32; 2]> {
        let [xy, zuv, address, color, shade, flags] = record;
        // Put Z bounds in spare style words so all three lookups are independent.
        let [lo, hi, ..] = self.rows[(usize::from(bank) << 16) + (zuv & 65535) as usize];
        let style = self.intern(
            [zuv, address & 0xffff0000, flags & 255, color],
            [shade, lo, hi, 0],
        )?;
        // The low flag byte is already part of the style; only AO travels
        // with XY. Copying both would overwrite the high byte of the row ID.
        Some([xy, style | ((flags & 0xff00) << 16)])
    }
}

#[derive(Clone, Copy, Default)]
struct Layer {
    compact: u32,
    indexed: u32,
    origin_row: u32,
}

pub(in super::super) struct Store {
    pub(super) records: wgpu::Buffer,
    pub(super) rows: wgpu::Buffer,
    pub(super) filter_inputs: std::sync::OnceLock<wgpu::BindGroup>,
    origins: wgpu::BindGroup,
    layers: Vec<[Layer; 2]>,
    pub(super) bytes: u64,
}

impl Store {
    pub(super) fn new(
        session: &PageResidencySession<'_>,
        ram: &RamGeometry,
        grid: &Grid,
        table: &indexed::Table,
        available: u64,
    ) -> Result<Option<Self>, RenderError> {
        let context = &session.context;
        let device = &context.device;
        let queue = &context.queue;
        let limits = device.limits();
        let max = limits
            .max_buffer_size
            .min(limits.max_storage_buffer_binding_size);
        let pages = grid.size.into_iter().product::<u32>() as usize;
        let count = (0..ram.len())
            .map(|i| {
                let page = ram.page(i).1;
                [&page.opaque, &page.translucent]
                    .into_iter()
                    .map(|l| (l.compact.len() + l.fallback.len()) as u64)
                    .sum::<u64>()
            })
            .sum::<u64>();
        let size = count * 8;
        let origin_bytes = pages as u64 * 16;
        let row_bytes = table.rows().len() as u64 * 16;
        let extra = (available
            .saturating_sub(size + origin_bytes)
            .min(max)
            .saturating_sub(row_bytes)
            / 16) as usize;
        let stream = session.stream.as_ref().unwrap();
        if count == 0
            || count > u64::from(u32::MAX)
            || size > max
            || origin_bytes > max
            || extra < 2
            || stream.max_inflight_bytes() < CHUNK as u64 * 8
        {
            return Ok(None);
        }
        let memory = device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        let records = super::buffer(
            device,
            "immutable page records",
            size,
            wgpu::BufferUsages::empty(),
        );
        if pollster::block_on(memory.pop()).is_some() {
            return Ok(None);
        }
        let mut palette = Palette::new(table.rows(), extra);
        let mut offsets = vec![[0.0; 4]; pages];
        let mut layers = vec![[Layer::default(); 2]; pages];
        // Bound both host scratch and outstanding queue writes during preparation.
        let mut chunk = Vec::with_capacity(CHUNK);
        let mut cursor = 0u32;
        let mut push = |data: [u32; 2], cursor: &mut u32| -> Result<(), RenderError> {
            chunk.push(data);
            *cursor += 1;
            if chunk.len() == CHUNK || u64::from(*cursor) == count {
                let start = u64::from(*cursor) - chunk.len() as u64;
                queue.write_buffer(&records, start * 8, bytemuck::cast_slice(&chunk));
                chunk.clear();
                queue.submit([]);
                session.wait_for_gpu()?;
            }
            Ok(())
        };
        for index in 0..ram.len() {
            let (origin, page) = ram.page(index);
            let slot = grid.page(origin);
            let [x, y, z] = instance::page_offset(origin, session.frame_origin);
            offsets[slot] = [x, y, z, 0.];
            for (dst, src) in layers[slot]
                .iter_mut()
                .zip([&page.opaque, &page.translucent])
            {
                dst.compact = cursor;
                for q in &src.compact {
                    let Some(data) = palette.compact(bytemuck::cast(*q)) else {
                        return Ok(None);
                    };
                    push(data, &mut cursor)?;
                }
                dst.indexed = cursor;
                if let indexed::Fallback::Indexed(quads, bank) = &src.fallback {
                    for q in quads {
                        let raw: [u32; 6] = bytemuck::cast(*q);
                        dst.origin_row = raw[2] & 65535;
                        let Some(data) = palette.indexed(raw, *bank) else {
                            return Ok(None);
                        };
                        push(data, &mut cursor)?;
                    }
                }
            }
        }
        debug_assert_eq!(u64::from(cursor), count);
        let memory = device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        let init = |label, contents: &[u8]| {
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some(label),
                contents,
                usage: wgpu::BufferUsages::STORAGE,
            })
        };
        let origins = init("immutable origins", bytemuck::cast_slice(&offsets));
        let rows = init(
            "coordinate and style rows",
            bytemuck::cast_slice(&palette.rows),
        );
        if pollster::block_on(memory.pop()).is_some() {
            return Ok(None);
        }
        let bytes = size + origins.size() + rows.size();
        let Some(origins) = ResidentPipelines::origin_group(context, &origins) else {
            return Ok(None);
        };
        if stream.trace() {
            eprintln!(
                "immutable: records={count} styles={} bytes={bytes} available={available} spills={}",
                (palette.rows.len() - table.rows().len()) / 2,
                palette.overflow.len()
            );
        }
        Ok(Some(Self {
            records,
            rows,
            filter_inputs: std::sync::OnceLock::new(),
            origins,
            layers,
            bytes,
        }))
    }
}

#[derive(Default)]
pub(in super::super) struct Draws {
    inputs: [Vec<Input>; 2],
    pub(in super::super) quads: u64,
    pub(in super::super) cutout: u64,
}

impl Draws {
    pub(in super::super) fn add(
        &mut self,
        session: &PageResidencySession<'_>,
        origin: [i32; 3],
        layer: &LayerRecords,
        translucent: bool,
        visible: &[bool; instance::FACE_GROUP_COUNT],
    ) -> bool {
        let visibility = session.visibility.as_ref().unwrap();
        let slot = visibility.grid.page(origin);
        let span = visibility.store.as_ref().unwrap().layers[slot][usize::from(translucent)];
        let before = self.quads;
        let offset = instance::page_offset(origin, session.frame_origin);
        for compact in [true, false] {
            let (ranges, cutout, first, origin_offset) = if compact {
                (
                    layer.compact_ranges.as_slice(),
                    layer.compact_cutout.as_slice(),
                    span.compact,
                    slot as u32 * 16,
                )
            } else {
                (
                    layer.fallback_ranges.as_slice(),
                    layer.fallback_cutout.as_slice(),
                    span.indexed,
                    span.origin_row,
                )
            };
            let inputs = &mut self.inputs[usize::from(!compact)];
            let page_start = inputs.len();
            for (group, &(start, count)) in ranges.iter().enumerate() {
                if count == 0 || !visible[group] {
                    continue;
                }
                self.quads += u64::from(count);
                self.cutout += u64::from(cutout[group]);
                if let Some(previous) = inputs[page_start..].last_mut()
                    && previous.first + previous.count == first + start
                {
                    previous.count += count;
                    continue;
                }
                inputs.push(Input {
                    first: first + start,
                    count,
                    compact,
                    bank: layer.fallback.bank(),
                    origin_offset,
                    origin: offset,
                });
            }
        }
        before != self.quads
    }

    pub(in super::super) fn submit(
        &self,
        session: &PageResidencySession<'_>,
        atlas: &wgpu::BindGroup,
        translucent: bool,
        limit: f32,
        probe: Option<(&tiles::Reducer, u64)>,
    ) {
        if self.quads == 0 {
            return;
        }
        let store = session.store().unwrap();
        let batch = Batch {
            session,
            atlas,
            origins: &store.origins,
            translucent,
            limit: if session.active_visibility().is_some() {
                limit
            } else {
                -1.0
            },
        };
        let mut encoder = batch.draw(&store.records, self.inputs.iter().flatten().copied());
        if let Some((probe, offset)) = probe {
            probe.encode(session, &mut encoder, offset);
        }
        session.context.queue.submit(Some(encoder.finish()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn indexed_flags_do_not_change_the_style_address() {
        let mut palette = Palette::new(&[[2.0f32, -4., 7., 1.].map(f32::to_bits)], 2);
        let packed = palette.indexed([0, 0, 0, 0, 0, 0x7f54], 0).unwrap();
        assert_eq!(packed[1] & 0xffffff, 1);
        assert_eq!(packed[1] >> 24, 0x7f);
        assert_eq!(palette.rows[1][2], 0x54);
        assert_eq!(palette.rows[2][1..3], [-4.0f32, 7.].map(f32::to_bits));
    }

    #[test]
    fn colliding_styles_remain_addressable_at_the_gpu_budget_limit() {
        // Vary texture and tint together to give all styles one probe sequence.
        let record = |id: u32| {
            let tint = 0xff000000 ^ id.rotate_left(19);
            [0, 0, 0, 0, 0x100010, tint, 0, 0x40000 | id]
        };
        let mut palette = Palette::new(&[], 2 * 65);
        for id in 0..65 {
            palette.compact(record(id)).unwrap();
        }
        assert_eq!(palette.compact(record(65)), None);
        for id in (0..65).rev() {
            let packed = palette.compact(record(id)).unwrap();
            let style = palette.rows[packed[1] as usize];
            assert_eq!(style[2], record(id)[7]);
            assert_eq!(style[3], record(id)[5]);
        }
    }

    #[test]
    fn palette_refuses_overflow_without_aliasing_lighting_or_geometry() {
        let mut palette = Palette::new(&[], 2);
        let mut quad = [0; 8];
        assert_eq!(palette.compact(quad), Some([0, 0]));
        quad[6] = 4;
        assert_eq!(palette.compact(quad), None);
        quad[6] = 0x03030303;
        quad[1] = 512;
        assert_eq!(palette.compact(quad), None);
        quad[1] = 0;
        quad[5] = 1;
        assert_eq!(palette.compact(quad), None);
        quad[5] = 0;
        assert_eq!(palette.compact(quad), Some([0, 0xff000000]));
    }
}

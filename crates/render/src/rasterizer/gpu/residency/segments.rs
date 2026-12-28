//! Opt-in per-flush GPU segment markers for the streaming path.
//!
//! Enabled by `BLOCKSCOPE_RESIDENCY_SEGMENTS=1`. `BLOCKSCOPE_RESIDENCY_SEGMENT_EVERY`
//! samples one flush in N (default 8) so the extra marker submissions stay
//! rare. Markers are pass-level, because encoder-level `write_timestamp`
//! returns zeros on this D3D12 configuration. No wait is inserted anywhere, so
//! the only change to the pipeline is the marker submissions themselves.
//!
//! Three markers bracket a sampled flush:
//!
//! * `begin` is submitted before staging, so it executes before the copy.
//! * `mid` is submitted after the staging view is dropped. wgpu attaches the
//!   pending writes to that submission, so `mid` executes after the copy.
//! * `end` is submitted after the draw, so it executes after the draw.
//!
//! `begin` to `mid` therefore contains the CPU staging gap as well as the copy:
//! the copy cannot start before the staging view is dropped and submitted.

use std::cell::{Cell, RefCell};

const SLOTS: u32 = 256;

/// One render layer's sampled streaming segments for a frame.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct StreamSegmentLayer {
    /// Sampled flushes this layer contributed.
    pub samples: u64,
    /// Bytes staged by the sampled flushes.
    pub bytes: u64,
    /// CPU time inside `write_buffer_with` and the record copies.
    pub cpu_staging_us: u64,
    /// CPU time encoding and submitting the draws of the sampled flushes.
    pub cpu_encode_us: u64,
    /// GPU time from the marker before staging to the marker after the copy.
    /// Contains the CPU staging gap as well as the copy itself.
    pub gpu_staging_plus_copy_us: u64,
    /// GPU time from the marker after the copy to the marker after the draw.
    pub gpu_draw_us: u64,
}

/// Sampled streaming segments for one frame, split by render layer.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct StreamSegments {
    pub opaque: StreamSegmentLayer,
    pub translucent: StreamSegmentLayer,
}

struct Record {
    translucent: bool,
    begin: u32,
    mid: u32,
    end: u32,
    bytes: u64,
    staging_us: u64,
    encode_us: u64,
}

pub(super) struct Segments {
    set: wgpu::QuerySet,
    resolve: wgpu::Buffer,
    read: wgpu::Buffer,
    period_ns: f32,
    every: u32,
    flushes: Cell<u32>,
    next_slot: Cell<u32>,
    records: RefCell<Vec<Record>>,
}

impl Segments {
    pub(super) fn new(device: &wgpu::Device, period_ns: f32, every: u32) -> Self {
        let bytes = (wgpu::QUERY_SIZE * SLOTS) as u64;
        Self {
            set: device.create_query_set(&wgpu::QuerySetDescriptor {
                label: Some("stream segment timestamps"),
                ty: wgpu::QueryType::Timestamp,
                count: SLOTS,
            }),
            resolve: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("stream segment resolve"),
                size: bytes,
                usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC,
                mapped_at_creation: false,
            }),
            read: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("stream segment readback"),
                size: bytes,
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            }),
            period_ns,
            every: every.max(1),
            flushes: Cell::new(0),
            next_slot: Cell::new(0),
            records: RefCell::new(Vec::new()),
        }
    }

    pub(super) fn reset(&self) {
        self.flushes.set(0);
        self.next_slot.set(0);
        self.records.borrow_mut().clear();
    }

    /// The three slots for this flush, or `None` when the flush is not
    /// sampled or the query set is exhausted.
    pub(super) fn begin_sample(&self) -> Option<(u32, u32, u32)> {
        let index = self.flushes.get();
        self.flushes.set(index + 1);
        if !index.is_multiple_of(self.every) {
            return None;
        }
        let base = self.next_slot.get();
        if base + 3 > SLOTS {
            return None;
        }
        self.next_slot.set(base + 3);
        Some((base, base + 1, base + 2))
    }

    pub(super) fn mark(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        color: &wgpu::TextureView,
        slot: u32,
    ) {
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("stream segment marker"),
        });
        encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("stream segment marker"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: color,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: Some(wgpu::RenderPassTimestampWrites {
                query_set: &self.set,
                beginning_of_pass_write_index: Some(slot),
                end_of_pass_write_index: None,
            }),
            occlusion_query_set: None,
            multiview_mask: None,
        });
        queue.submit(Some(encoder.finish()));
    }

    pub(super) fn record(
        &self,
        translucent: bool,
        slots: (u32, u32, u32),
        bytes: u64,
        staging_us: u64,
        encode_us: u64,
    ) {
        self.records.borrow_mut().push(Record {
            translucent,
            begin: slots.0,
            mid: slots.1,
            end: slots.2,
            bytes,
            staging_us,
            encode_us,
        });
    }

    /// Submit the resolve and the copy to the readback buffer. This adds one
    /// submission and no wait.
    pub(super) fn resolve(&self, device: &wgpu::Device, queue: &wgpu::Queue) {
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("stream segment resolve"),
        });
        encoder.resolve_query_set(&self.set, 0..SLOTS, &self.resolve, 0);
        encoder.copy_buffer_to_buffer(
            &self.resolve,
            0,
            &self.read,
            0,
            (wgpu::QUERY_SIZE * SLOTS) as u64,
        );
        queue.submit(Some(encoder.finish()));
    }

    /// Read the resolved ticks and aggregate them. Blocks until the resolve
    /// has landed, so call it outside the measured frame.
    pub(super) fn read(&self, device: &wgpu::Device) -> Option<StreamSegments> {
        let slice = self.read.slice(..);
        let (sender, receiver) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |result| {
            let _ = sender.send(result);
        });
        device.poll(wgpu::PollType::wait_indefinitely()).ok()?;
        receiver.recv().ok()?.ok()?;
        let ticks: Vec<u64> = {
            let view = slice.get_mapped_range().ok()?;
            (0..SLOTS as usize)
                .map(|index| {
                    let bytes: [u8; 8] = view[index * 8..index * 8 + 8].try_into().unwrap();
                    u64::from_le_bytes(bytes)
                })
                .collect()
        };
        self.read.unmap();

        let micros = |ticks: u64| (ticks as f64 * f64::from(self.period_ns) / 1000.0) as u64;
        let mut segments = StreamSegments::default();
        for record in self.records.borrow().iter() {
            let layer = if record.translucent {
                &mut segments.translucent
            } else {
                &mut segments.opaque
            };
            layer.samples += 1;
            layer.bytes += record.bytes;
            layer.cpu_staging_us += record.staging_us;
            layer.cpu_encode_us += record.encode_us;
            layer.gpu_staging_plus_copy_us +=
                micros(ticks[record.mid as usize].saturating_sub(ticks[record.begin as usize]));
            layer.gpu_draw_us +=
                micros(ticks[record.end as usize].saturating_sub(ticks[record.mid as usize]));
        }
        Some(segments)
    }
}

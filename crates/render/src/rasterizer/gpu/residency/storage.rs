use super::backend::GpuContext;
use super::residency_alloc::{ARENA_INCREMENT_BYTES, Allocation, ByteArena, class_bytes};
use super::residency_encode::{LayerRecords, PageRecords};
use super::residency_fallback::{FallbackAllocation, FallbackArena};
use super::{compact, instance};
use crate::RenderError;
use std::sync::Arc;

pub(super) const COMPACT_STRIDE: u64 = std::mem::size_of::<compact::CompactQuad>() as u64;
pub(super) const FALLBACK_STRIDE: u64 = std::mem::size_of::<instance::GpuQuad>() as u64;
const FALLBACK_INCREMENT: u64 = 16 * 1024 * 1024;

// Ranges stay relative to each allocation; the uniform slot supplies the page
// origin independently of arena placement. Encoded records survive eviction in
// the host cache and are immutable after encoding.
pub(super) struct CachedPage {
    pub(super) last_wanted: u64,
    // A promoted RAM page reserves both complete layers. Only the faces
    // selected by a draw need to be populated before the first use.
    pub(super) ready_faces: u8,
    pub(super) compact: Option<Allocation>,
    pub(super) uniform: usize,
    pub(super) fallback: Option<FallbackAllocation>,
    pub(super) translucent: LayerAllocation,
    pub(super) records: Arc<PageRecords>,
}

impl CachedPage {
    pub(super) fn bytes(&self) -> u64 {
        self.compact.map_or(0, |a| a.class)
            + self.fallback.map_or(0, |a| a.len)
            + self.translucent.bytes()
    }

    pub(super) fn record_bytes(&self) -> u64 {
        self.records.record_bytes()
    }

    pub(super) fn compact_len(&self) -> Option<usize> {
        if self.compact.is_none() && self.translucent.compact.is_none() {
            return None;
        }
        Some(self.records.opaque.compact.len() + self.records.translucent.compact.len())
    }

    pub(super) fn fallback_len(&self) -> usize {
        self.records.opaque.fallback.len() + self.records.translucent.fallback.len()
    }
}

pub(super) fn charged_bytes(records: &LayerRecords) -> Option<u64> {
    let compact = records.compact.len() as u64 * COMPACT_STRIDE;
    let compact_charge = if compact == 0 {
        0
    } else {
        class_bytes(compact)?
    };
    Some(compact_charge + records.fallback.len() as u64 * FALLBACK_STRIDE)
}

pub(super) fn require_wboit(
    has_translucent: bool,
    supported: bool,
    adapter: &str,
) -> Result<(), RenderError> {
    if has_translucent && !supported {
        return Err(RenderError::unavailable(format!(
            "{adapter} cannot draw resident translucent pages: WBOIT is unsupported"
        )));
    }
    Ok(())
}

#[derive(Default)]
pub(super) struct LayerAllocation {
    pub(super) compact: Option<Allocation>,
    pub(super) fallback: Option<FallbackAllocation>,
}

impl LayerAllocation {
    pub(super) fn bytes(&self) -> u64 {
        self.compact.map_or(0, |a| a.class) + self.fallback.map_or(0, |a| a.len)
    }
}

pub(super) struct LayerArenas {
    pub(super) compact: ByteArena,
    pub(super) fallback: FallbackArena,
}

impl LayerArenas {
    pub(super) fn new(context: &GpuContext) -> Result<Self, RenderError> {
        let device = &context.device;
        let max_buffer = device.limits().max_buffer_size;
        Ok(Self {
            compact: ByteArena::new(
                device,
                COMPACT_STRIDE,
                "page translucent compact",
                max_buffer,
            )?,
            fallback: FallbackArena::new(
                device,
                "page translucent fallback",
                FALLBACK_INCREMENT,
                max_buffer,
            )?,
        })
    }

    pub(super) fn capacity(&self) -> u64 {
        self.compact.capacity() + self.fallback.capacity()
    }

    pub(super) fn free(&mut self, allocation: LayerAllocation) {
        free_layer(&mut self.compact, &mut self.fallback, allocation);
    }
}

pub(super) fn free_layer(
    compact: &mut ByteArena,
    fallback: &mut FallbackArena,
    allocation: LayerAllocation,
) {
    if let Some(a) = allocation.compact {
        compact.free(a);
    }
    if let Some(a) = allocation.fallback {
        fallback.free(a);
    }
}

// Reserve before staging. A failed second layer rolls back the first without
// uploading records for a page that will not be admitted.
pub(super) fn allocate_layer(
    backing: Option<&GpuContext>,
    compact: &mut ByteArena,
    fallback: &mut FallbackArena,
    records: &LayerRecords,
    remaining: u64,
    capacity_ceiling: u64,
    mut before_growth: Option<impl FnMut(u64)>,
) -> Result<Option<LayerAllocation>, RenderError> {
    let compact_bytes = records.compact.len() as u64 * COMPACT_STRIDE;
    let fallback_bytes = records.fallback.len() as u64 * FALLBACK_STRIDE;
    let Some(charge) = charged_bytes(records) else {
        return Ok(None);
    };
    if charge > remaining {
        return Ok(None);
    }
    if compact_bytes > 0 && !compact.can_alloc(compact_bytes) {
        let old = if before_growth.is_some() {
            compact.capacity()
        } else {
            0
        };
        if compact.capacity() + fallback.capacity() + ARENA_INCREMENT_BYTES + old > capacity_ceiling
        {
            return Ok(None);
        }
        if let (Some(context), Some(trim)) = (backing, &mut before_growth) {
            finish_copies(context)?;
            let peak = compact.capacity() + ARENA_INCREMENT_BYTES + old + fallback.buffer().size();
            trim(capacity_ceiling - peak);
        }
        if !compact.grow(compact_bytes, backing)? {
            return Ok(None);
        }
    }
    if fallback_bytes > fallback.largest_free() {
        let old = if before_growth.is_some() {
            fallback.capacity()
        } else {
            0
        };
        let increment = fallback_bytes.max(FALLBACK_INCREMENT);
        if compact.capacity() + fallback.capacity() + increment + old > capacity_ceiling {
            return Ok(None);
        }
        if let (Some(context), Some(trim)) = (backing, &mut before_growth) {
            let new_size = fallback.buffer_size_after(increment);
            let old_size = fallback.buffer().size();
            if new_size > old_size {
                finish_copies(context)?;
                trim(capacity_ceiling - (compact.capacity() + new_size + old_size));
            }
        }
        if !fallback.grow(increment, backing) {
            return Ok(None);
        }
    }
    let mut allocation = LayerAllocation::default();
    if compact_bytes > 0 {
        let Some(a) = compact.alloc(compact_bytes) else {
            return Ok(None);
        };
        allocation.compact = Some(a);
    }
    if fallback_bytes > 0 {
        let Some(a) = fallback.alloc(fallback_bytes, records.fallback.stride() as u64) else {
            free_layer(compact, fallback, allocation);
            return Ok(None);
        };
        allocation.fallback = Some(a);
    }
    Ok(Some(allocation))
}

// The old arena remains live until its copy finishes. Retire earlier growths
// before allocating another destination, independently of frame cadence.
fn finish_copies(context: &GpuContext) -> Result<(), RenderError> {
    context.queue.submit([]);
    context
        .device
        .poll(wgpu::PollType::wait_indefinitely())
        .map(|_| ())
        .map_err(|e| RenderError::gpu(format!("waiting for arena growth: {e}")))
}

#[cfg(test)]
mod tests {
    use super::require_wboit;
    use crate::RenderErrorCode;

    #[test]
    fn unsupported_wboit_refuses_only_translucent_pages_and_names_the_adapter() {
        assert!(require_wboit(false, false, "test adapter").is_ok());
        assert!(require_wboit(true, true, "test adapter").is_ok());
        let error = require_wboit(true, false, "test adapter").unwrap_err();
        assert_eq!(error.code, RenderErrorCode::BackendUnavailable);
        assert!(error.message.contains("test adapter"));
        assert!(error.message.contains("WBOIT"));
    }
}

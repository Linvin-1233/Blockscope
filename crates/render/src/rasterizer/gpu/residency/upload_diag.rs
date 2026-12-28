use std::cell::RefCell;
use std::collections::BTreeMap;

/// Host-to-device vertex records for one upload source.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct ResidencyLayerUpload {
    pub compact_bytes: u64,
    pub fallback_bytes: u64,
    pub vertex_bytes: u64,
}

/// One frame's complete host geometry upload attribution.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct ResidencyUploadDiagnostics {
    pub opaque_stream: ResidencyLayerUpload,
    pub translucent_stream: ResidencyLayerUpload,
    pub opaque_cache: ResidencyLayerUpload,
    pub translucent_cache: ResidencyLayerUpload,
    pub origin_bytes: u64,
    pub host_bytes: u64,
    pub repeated_stream_bytes: u64,
    pub reload_bytes: u64,
    pub reloads: u64,
    pub reload_interval_frames: u64,
}

#[derive(Debug, Default)]
pub(super) struct UploadDiagnostics(RefCell<UploadState>);

#[derive(Debug, Default)]
struct UploadState {
    current: ResidencyUploadDiagnostics,
    previous: BTreeMap<StreamKey, ()>,
    next: BTreeMap<StreamKey, ()>,
    evicted: BTreeMap<([i32; 3], bool), u64>,
    frame: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct StreamKey {
    origin: [i32; 3],
    translucent: bool,
    compact: bool,
    group: usize,
    first: u32,
    count: u32,
}

impl super::PageResidencySession<'_> {
    /// Count every host geometry write when explicitly enabled. Disabled by
    /// default so frame scoring retains its existing metadata overhead.
    pub fn set_upload_diagnostics_enabled(&mut self, enabled: bool) {
        self.upload_diagnostics = enabled.then(UploadDiagnostics::default);
    }

    /// Last frame's exact vertex, cache, origin and repeated-transfer counts.
    pub fn residency_upload_diagnostics(&self) -> ResidencyUploadDiagnostics {
        self.upload_diagnostics.as_ref().map_or_else(
            ResidencyUploadDiagnostics::default,
            UploadDiagnostics::snapshot,
        )
    }
}

impl UploadDiagnostics {
    pub(super) fn begin_frame(&self) {
        let mut state = self.0.borrow_mut();
        state.current = ResidencyUploadDiagnostics::default();
        state.next.clear();
        state.frame += 1;
    }

    fn layer(state: &mut UploadState, cache: bool, translucent: bool) -> &mut ResidencyLayerUpload {
        match (cache, translucent) {
            (false, false) => &mut state.current.opaque_stream,
            (false, true) => &mut state.current.translucent_stream,
            (true, false) => &mut state.current.opaque_cache,
            (true, true) => &mut state.current.translucent_cache,
        }
    }

    pub(super) fn stream(
        &self,
        origin: [i32; 3],
        translucent: bool,
        compact: bool,
        group: usize,
        range: std::ops::Range<u32>,
        bytes: u64,
    ) {
        let mut state = self.0.borrow_mut();
        let target = Self::layer(&mut state, false, translucent);
        if compact {
            target.compact_bytes += bytes;
        } else {
            target.fallback_bytes += bytes;
        }
        target.vertex_bytes += bytes;
        let key = StreamKey {
            origin,
            translucent,
            compact,
            group,
            first: range.start,
            count: range.end - range.start,
        };
        state.next.insert(key, ());
        if state.previous.contains_key(&key) {
            state.current.repeated_stream_bytes += bytes;
        }
    }

    pub(super) fn cache(&self, origin: [i32; 3], translucent: bool, compact: u64, fallback: u64) {
        let mut state = self.0.borrow_mut();
        let target = Self::layer(&mut state, true, translucent);
        target.compact_bytes += compact;
        target.fallback_bytes += fallback;
        target.vertex_bytes += compact + fallback;
        if let Some(evicted) = state.evicted.remove(&(origin, translucent)) {
            state.current.reload_bytes += compact + fallback;
            state.current.reloads += 1;
            state.current.reload_interval_frames += state.frame - evicted;
        }
    }

    pub(super) fn evicted(&self, origin: [i32; 3], translucent: bool) {
        let mut state = self.0.borrow_mut();
        let frame = state.frame;
        state.evicted.insert((origin, translucent), frame);
    }

    pub(super) fn origins(&self, bytes: u64) {
        self.0.borrow_mut().current.origin_bytes += bytes;
    }

    pub(super) fn end_frame(&self) {
        let mut borrowed = self.0.borrow_mut();
        let state = &mut *borrowed;
        std::mem::swap(&mut state.previous, &mut state.next);
        state.current.host_bytes = state.current.opaque_stream.vertex_bytes
            + state.current.translucent_stream.vertex_bytes
            + state.current.opaque_cache.vertex_bytes
            + state.current.translucent_cache.vertex_bytes
            + state.current.origin_bytes;
    }

    pub(super) fn snapshot(&self) -> ResidencyUploadDiagnostics {
        self.0.borrow().current
    }
}

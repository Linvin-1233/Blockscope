# Spec: Residency Host Cache

**Status:** draft for review
**Date:** 2026-12-02
**Parent:** `tasks/interactive-framerate-layers-spec.md`, "Layer 3: Residency".
Follows `tasks/residency-byte-arena-spec.md`.

## Objective

`PageResidencySession` meshes a page when the camera first wants it and
throws the encoded records away when the page is evicted. Turn the camera
away and back and the page is meshed again. On `000001` a page takes about
15 ms to mesh and encode; on `000003` under 1 ms; a pan across a build
re-meshes every page it crosses, every time it crosses it.

The host has 48 GB of RAM and the card a 2.36 GB working set. The records
for every page the camera can reach are a few gigabytes at most. Keep
them: when a page is evicted from the arenas, its records go into a
bounded host cache keyed by page origin; when the page is wanted again,
the records are uploaded from the cache instead of meshed.

Who benefits: any interactive session where the camera returns to pages
it has seen. The second visit costs an upload, not a mesh.

Success looks like: a camera that leaves a page and comes back uploads it
from the host cache and never calls the mesher for it twice; the image is
byte-identical to the session without the cache at every tested camera;
the first load is unchanged.

## Decisions (2026-12-02)

- **Eviction order is LRU.** `take` stamps the entry; a full budget
  evicts the lowest stamp. A camera that pans back and forth keeps the
  pages nearest the current view.
- **Budget is a fraction of host RAM**, not a fixed byte count: ten
  percent of total physical memory, with a floor of 64 MiB and a ceiling
  of 8 GiB. `blockscope-render` does not detect RAM; `blockscope-cli`
  already does (`capacity.rs`, three platforms). The render crate exposes
  `host_cache_budget(total_ram_bytes) -> u64` as a pure function and
  takes the resulting bytes as a parameter. The caller detects and passes,
  so the render crate stays free of platform probes and of a dependency
  on the cli crate.
- **No change to `new`'s signature.** A builder:
  `PageResidencySession::new(..)?.with_host_cache_bytes(bytes)`. The
  default when the builder is not used is the fraction applied to a
  conservative 8 GiB assumption, so an unmigrated caller gets a sane cache
  without a probe. The bench detects and passes the real number.

## Scope

- `HostCache`: `BTreeMap<[i32; 3], (u64 stamp, Arc<PageRecords>)>` plus a
  byte budget and a monotonic stamp counter. `take` removes and stamps
  nothing (the entry leaves); `insert` stamps with the next counter value;
  a full budget evicts the lowest stamp. `peek` is not needed: a hit is
  always followed by an upload, so `take` is the right primitive and the
  page's `Arc` moves back into `CachedPage`.
- `PageRecords` becomes `Arc`-shared. `CachedPage` keeps its `Arc` so
  eviction can move the records into the cache without cloning. Records
  are immutable after encode, so sharing is safe.
- The load path: on a cache hit, skip `build_page` and `encode_page` and
  upload the cached records. On a miss, mesh as today, then keep the
  `Arc` in the page so eviction can cache it.
- The cache is keyed by origin only. `encode_page` reads `options.lighting`
  and `frame_origin`; both are fixed at `new` and `draw_frame` rejects
  size changes but not lighting changes, so the session must reject a
  frame whose `lighting` differs from the base options, as it does for
  supersample. Without that the cache could serve records encoded under
  another lighting profile.
- Budget: `host_cache_budget(total_ram_bytes)` is ten percent, clamped to
  64 MiB..8 GiB, with zero meaning "no cache" for tests and for callers
  that want the old behaviour. Counted as `compact.len() * 32 +
  fallback.len() * 92`, the record bytes, not the class-aligned charge.
- Statistics: `host_cache_hits`, `host_cache_misses`, `host_cache_bytes`
  on `RenderStatistics`, and the same in the bench JSON.
- The cache lives for the session's lifetime. It is not shared between
  sessions; `GpuFrameSession` is unaffected.

### Non-goals

- Sharing the cache across sessions or processes.
- Caching the `MeshPage` (pre-encode). The encoded records are what the
  arenas take; the mesh is the larger and shorter-lived form.
- Caching across lighting profiles (see the key constraint above).
- Pre-meshing pages the camera has not asked for. That is prefetch and is
  a separate decision.
- Changing the arenas, the budget clamp, or any pixel.

## Commands

```bash
cargo test -p blockscope-render --features gpu --lib residency
cargo test -p blockscope-render --features gpu --test gpu gpu_page_residency
cargo test -p blockscope-render --features gpu --test gpu
cargo fmt --all --check
cargo clippy --workspace --all-targets --features blockscope-render/gpu,blockscope-cli/gpu -- -D warnings
cargo run --release -p blockscope-cli --features gpu --example page_residency_bench -- \
  D:/vscodeProj/Blockscope/fixtures/private/000003.litematic \
  D:/vscodeProj/Blockscope/fixtures/private/texture/26.2-Fabric.jar 1280 720 4 512 200
```

## Project Structure

```
crates/render/src/rasterizer/gpu/residency_cache.rs   → new: HostCache, pure CPU, unit tested
crates/render/src/rasterizer/gpu/residency.rs         → cache field, hit/miss on load, insert on evict, lighting guard
crates/render/src/rasterizer/gpu/residency_encode.rs  → PageRecords: Clone or Arc-shared; a byte count method
crates/render/tests/gpu.rs                            → revisit test with a mesher call counter; parity unchanged
crates/cli/examples/page_residency_bench.rs           → cache stats; a second-camera pass that measures revisit
docs/performance-interactive.md                       → "Host cache" row: revisit load time vs first load
tasks/todo.md
```

## Code Style

Rust, `rustfmt`, 4 spaces, max width 100. `//` comments explain intent.

```rust
// Example: the load path's branch.
let records = match self.host_cache.take(origin) {
    Some(records) => {
        self.host_cache_hits += 1;
        records
    }
    None => {
        self.host_cache_misses += 1;
        Arc::new(self.mesh_page(origin, options)?)
    }
};
```

## Testing Strategy

- Unit tests in `residency_cache.rs`, no device:
  - insert then take returns the same records; take removes the entry.
  - a full budget evicts the oldest entry; the byte count stays at or
    below the budget.
  - inserting a page already present replaces it and charges once.
  - `bytes` counts record bytes, not class sizes.
- GPU integration tests in `crates/render/tests/gpu.rs`:
  1. `scattered_pages_scene(100)`: load at auto-fit, zoom 8x onto one
     page (evicts 99), zoom back: every page is resident again, the
     mesher was called exactly 100 times in total (not 199), and the
     image matches the flat session byte for byte.
  2. A lighting change on a later frame is refused with
     `INVALID_RENDER_OPTIONS`, as a supersample change is.
  3. With a zero-byte cache the same revisit re-meshes (100 more calls),
     which proves the counter measures the cache and not the load path.
- The mesher call count needs a test hook: a `#[cfg(test)]` counter on
  `PageResidencySession`, or the test wraps `PageMesher` behind a
  counting catalog. Prefer the counter; it is one `Cell<u64>`.
- Measurement gate: the bench runs a second camera pass that returns to
  the first camera and reports `revisitMs` beside `loadMs`.

## Boundaries

- Always: byte parity at every tested camera; the first load does the
  same work as before; the cache never grows past its budget; the
  numbers go in the doc with the command.
- Ask first: changing the default cache size after measurement; adding
  a public builder that changes `new`'s signature.
- Never: change the image at a given camera; serve records encoded under
  a different lighting; let the cache hold a `MeshPage`.

## Success Criteria

- A revisit of an evicted page never calls the mesher: 100 pages, zoom
  away, zoom back, 100 mesh calls in total. **Met:** 100 mesh calls, 73
  hits (73 left at 8x; the viewport margin keeps the other 27 in view).
  With a zero-byte cache the same revisit makes 73 more mesh calls.
- `revisitMs` on `000003` is below `loadMs` for the same pages.
  **Met:** 289 ms against 806 ms, 1,919 hits and 0 misses; with the cache
  off, 776 ms and 1,919 misses.
- Every existing GPU test passes with unchanged assertions. **Met:** 49
  GPU tests.
- The first-load `loadMs` at every budget is within noise of the
  previous slice's row. **Met:** `000003` 512 MB 806 ms against 836 ms;
  `000001` 1024 MB 3.9 s against 4.0 s.

## Deviations from the Plan

- **The bench detects RAM itself.** The plan had it use
  `Capacity::detect()`, but the cli's `capacity` module is private to the
  binary crate and an example cannot reach it. The bench carries a
  minimal `total_ram_bytes()` (Win32 and `/proc/meminfo`) marked as
  diagnostic; the render crate still has no probe, and the engine session
  should pass the budget from `Capacity::detect()` when it lands.
- **No test hook for the mesh count.** `loaded_pages - host_cache_hits`
  is the mesh count, so the integration tests read the statistics and no
  `#[cfg(test)]` counter was added.
- **Revisit does not evict every page.** The viewport margin keeps 27 of
  100 pages in view at 8x. The test asserts the evicted count equals the
  hit count, which is the invariant that matters, rather than 99.

## Open Questions

- Resolved: LRU, via a stamp on insert and the lowest stamp evicted.
- Resolved: budget is ten percent of host RAM, clamped 64 MiB..8 GiB,
  detected by the caller and passed in; `host_cache_budget` is the pure
  function.
- Resolved: no change to `new`; `with_host_cache_bytes` is the builder.
- Whether to keep records for pages still resident in the arenas too.
  They are already in `CachedPage`; caching them again doubles host
  memory for them. Default: no, insert only on eviction.
- Prefetch: with the cache warm, the loader could upload pages the
  camera is about to want before it asks. Out of scope; the revisit
  measurement will say whether the upload alone is fast enough.
- The default budget when the builder is not used assumes 8 GiB of RAM
  (800 MB cache). A caller that never migrates to the builder gets a
  sane cache but not a measured one. The bench and the engine session
  pass the real number.

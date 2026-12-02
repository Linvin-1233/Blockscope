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

## Scope

- `HostCache`: `BTreeMap<[i32; 3], Arc<PageRecords>>` plus a byte budget
  and a FIFO/LRU eviction order. `insert` on page eviction, `take` on
  page load. Insertion when the budget is full evicts the oldest entry.
- `PageRecords` becomes `Arc`-shared. `CachedPage` keeps its `Arc` so
  eviction can move the records into the cache without cloning.
  Records are immutable after encode, so sharing is safe.
- The load path: on a cache hit, skip `build_page` and `encode_page` and
  upload the cached records. On a miss, mesh as today, then keep the
  `Arc` in the page so eviction can cache it.
- The cache is keyed by origin only. `encode_page` reads `options.lighting`
  and `frame_origin`; both are fixed at `new` and `draw_frame` rejects
  size changes but not lighting changes, so the session must reject a
  frame whose `lighting` differs from the base options, as it does for
  supersample. Without that the cache could serve records encoded under
  another lighting profile.
- Budget: a fraction of host RAM, `HOST_CACHE_RAM_PERCENT` (10), probed
  once at `new`. On the 48 GB reference host that is 4.8 GB, which holds
  every page `000001`'s camera can reach (about 2.6 GB of records) and
  all of `000003` many times over. A builder, `with_host_cache_bytes`,
  overrides the fraction; `new`'s signature does not change. When the
  host's RAM cannot be probed the budget is 1 GiB. Counted as
  `compact.len() * 32 + fallback.len() * 92`, the record bytes, not the
  class-aligned charge.
- Statistics: `host_cache_hits`, `host_cache_misses`, `host_cache_bytes`
  on `RenderStatistics`, and the same in the bench JSON.
- The cache lives for the session's lifetime. It is not shared between
  sessions; `GpuFrameSession` is unaffected.

### Decisions (2026-12-02)

- **Eviction is LRU.** `take` stamps the entry; a full budget evicts the
  lowest stamp. A camera that pans back and forth keeps the pages nearest
  the current view.
- **The budget is a share of host RAM**, not a fixed byte count, so an
  8 GB laptop and a 48 GB workstation both get a sensible default.
- **The builder sets the budget.** `PageResidencySession::new` keeps its
  seven parameters; `with_host_cache_bytes` returns a session built with
  the override. Implemented as a `PageResidencyOptions` struct that `new`
  delegates to, so there is one construction path.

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
  away, zoom back, 100 mesh calls in total. **Met or not, measured.**
- `revisitMs` on `000003` is below `loadMs` for the same pages; the
  exact ratio is recorded, not predicted.
- Every existing GPU test passes with unchanged assertions.
- The first-load `loadMs` at every budget is within noise of the
  previous slice's row.

## Open Questions

- Whether to keep records for pages still resident in the arenas too.
  They are already in `CachedPage`; caching them again doubles host
  memory for them. Default: no, insert only on eviction.
- Prefetch: with the cache warm, the loader could upload pages the
  camera is about to want before it asks. Out of scope; the revisit
  measurement will say whether the upload alone is fast enough.
- Host RAM probe. `sysinfo` is not a dependency; the probe is a small
  `cfg`-gated function per platform (`GlobalMemoryStatusEx` on Windows,
  `sysconf(_SC_PHYS_PAGES) * sysconf(_SC_PAGE_SIZE)` on Linux) behind
  one `host_ram_bytes() -> Option<u64>` with a `None` fallback of 1 GiB.
  If a crate the workspace already depends on exposes it, use that
  instead.

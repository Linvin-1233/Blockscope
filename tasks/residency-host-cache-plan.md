# Plan: Residency Host Cache

Spec: `tasks/residency-host-cache-spec.md`

## Overview

`PageResidencySession` drops a page's encoded records when it evicts the
page. This slice keeps them in a bounded LRU cache in host memory and
uploads from it when the camera returns, so a revisit costs an upload
instead of a mesh. The arenas, the budget clamp, and the image do not
change.

## Architecture Decisions

- **`HostCache` is a pure CPU type in its own module.** `BTreeMap<origin,
  (stamp, Arc<PageRecords>)>`, a byte budget, a monotonic stamp. `take`
  removes; `insert` stamps and evicts the lowest stamp while over budget.
  No device, no `wgpu`, unit tested without a GPU. The session owns one
  and is its only caller.
- **`PageRecords` is shared through `Arc`.** `CachedPage` holds the
  `Arc` it uploaded from; `evict_page` moves it into the cache. There is
  no clone of record bytes on either path. The host cost is the resident
  pages' records plus the cache's, bounded by the VRAM budget plus the
  cache budget.
- **The caller detects RAM; the render crate computes the fraction.**
  `host_cache_budget(total_ram_bytes)` is ten percent clamped to
  64 MiB..8 GiB, in `residency_cache.rs`. `blockscope-cli` already has
  `Capacity::detect()`; the bench uses it and passes the result through
  `with_host_cache_bytes`. No platform probe in the render crate, no
  dependency from render on cli.
- **Builder, not a new parameter.** `new` already carries seven arguments
  under `clippy::too_many_arguments`. `with_host_cache_bytes(self, bytes)
  -> Self` sets the budget after construction; the cache is created inside
  `new` with the default (the fraction of an assumed 8 GiB) and the
  builder replaces its budget.
- **Lighting is pinned at `new`.** `encode_page` reads `options.lighting`.
  The cache is keyed by origin alone, so `draw_frame` must reject a frame
  whose lighting differs from `base_options.lighting`, the way it rejects
  a supersample change. Without the guard a cached record encoded under
  flat lighting could be uploaded into an AO frame.
- **Zero bytes disables the cache.** Tests that need the old behaviour
  and callers that want no host cost pass `with_host_cache_bytes(0)`.

## Components

| Component | File | Change |
| --- | --- | --- |
| `HostCache`, `host_cache_budget` | `crates/render/src/rasterizer/gpu/residency_cache.rs` (new) | LRU map, budget, hit/miss counters; unit tests |
| Records | `residency_encode.rs` | `PageRecords::record_bytes()`; nothing else changes |
| Session | `residency.rs` | `host_cache` field, `records: Arc<PageRecords>` on `CachedPage`, hit/miss in the load loop, insert in `evict_page`, lighting guard in `draw_frame`, `with_host_cache_bytes`, `#[cfg(test)]` mesh counter |
| Statistics | `crates/render/src/rasterizer.rs` | `host_cache_hits`, `host_cache_misses`, `host_cache_bytes` on `RenderStatistics` |
| Tests | `crates/render/tests/gpu.rs` | revisit test with the mesh counter; lighting guard; zero-cache control |
| Bench | `crates/cli/examples/page_residency_bench.rs` | detect RAM, pass the budget, second camera pass, `revisitMs`, cache stats |
| Docs | `docs/performance-interactive.md`, `tasks/todo.md` | "Host cache" row |

## Order

1. `residency_cache.rs` with unit tests. Gate: `cargo test -p
   blockscope-render --features gpu --lib residency_cache`; nothing else
   changes.
2. Session wiring: `Arc<PageRecords>`, hit/miss on load, insert on evict,
   `with_host_cache_bytes`, statistics fields, lighting guard. Gate:
   every GPU test passes byte-identically with unchanged assertions; the
   lighting guard test passes.
3. Mesh counter and the revisit test. Gate: 100 pages, zoom away, zoom
   back, 100 mesh calls; with a zero cache, 200.
4. Bench: RAM detection, second camera pass, `revisitMs`; `000003` and
   `000001` rows; docs.

Steps are sequential. Step 2 is the one that changes `CachedPage` and
`draw_frame`; step 3 only adds a test hook and tests; step 4 only the
cli example and docs.

## Risks

- **Host memory doubles for resident pages.** `CachedPage` now holds
  `Arc<PageRecords>` while the arenas hold the same bytes in VRAM. On
  `000001` at 1.4 GB charged that is about 1.2 GB of host records on top
  of the cache. Bounded, and the host has 48 GB; the bench reports
  `hostCacheBytes` so it is visible.
- **Lighting guard breaks a caller that changed lighting mid-session.**
  No caller does: `draw_frame` already pins size and supersample, and the
  engine session takes lighting from `RenderOptions` at `new`. The guard
  is additive.
- **`Arc` on the hot path.** One refcount bump per page load and one per
  eviction; the load already meshes on a worker thread and uploads
  megabytes. Not measurable.
- **Test hook on a public type.** The mesh counter is `#[cfg(test)]` and
  private; the integration tests are in the same crate's `tests/`
  directory and cannot see private items, so the counter is exposed
  through a `#[cfg(test)] pub fn mesh_calls()` or, cleaner, the test
  counts through `RenderStatistics::loaded_pages` minus cache hits. Use
  the statistics: `loaded_pages` counts uploads, `host_cache_hits` counts
  uploads from cache, so mesh calls are `loaded_pages - host_cache_hits`.
  No hook needed.
- **Stale binary after `.wgsl` edits.** Not applicable: no shader edits.

## Verification

```bash
cargo test -p blockscope-render --features gpu --lib residency_cache
cargo test -p blockscope-render --features gpu --test gpu gpu_page_residency
cargo test -p blockscope-render --features gpu --test gpu
cargo fmt --all --check
cargo clippy --workspace --all-targets --features blockscope-render/gpu,blockscope-cli/gpu -- -D warnings
cargo run --release -p blockscope-cli --features gpu --example page_residency_bench -- \
  D:/vscodeProj/Blockscope/fixtures/private/000003.litematic \
  D:/vscodeProj/Blockscope/fixtures/private/texture/26.2-Fabric.jar 1280 720 4 512 200
```

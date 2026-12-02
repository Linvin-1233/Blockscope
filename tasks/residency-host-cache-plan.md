# Plan: Residency Host Cache

Spec: `tasks/residency-host-cache-spec.md`

## Overview

`PageResidencySession` meshes a page on first want and drops the encoded
records on eviction. This slice keeps evicted records in a bounded LRU on
the host, sized as a share of physical RAM, and uploads from it when the
camera returns. `PageRecords` becomes `Arc`-shared so eviction moves the
records into the cache without copying. The image does not change.

## Architecture Decisions

- **Records are immutable after encode, so they are shared.** `CachedPage`
  holds `Arc<PageRecords>` alongside its arena allocations. Eviction
  pushes the `Arc` into the cache; a hit pulls it out and uploads. The
  arenas still own the GPU bytes; the host copy is the source for the next
  upload. A page that is resident and cached at once would hold two
  references to one allocation, not two copies, so "insert only on
  eviction" is a policy for the byte budget, not a correctness rule.
- **LRU by stamp.** `HostCache` keeps a monotonically increasing clock.
  `take` and `insert` stamp the entry; eviction removes the lowest stamp.
  The clock is a `u64` counter, not wall time, so the order is
  deterministic under test.
- **The cache is keyed by origin alone, and the session guards what the
  key does not carry.** `encode_page` reads `lighting` and `frame_origin`.
  `frame_origin` is fixed at `new`; `lighting` comes in on every frame, so
  `draw_frame` rejects a frame whose `lighting` differs from the base
  options, next to the existing supersample check.
- **Budget is a share of host RAM, probed in `render`.** `host_memory.rs`
  has one `host_ram_bytes() -> Option<u64>` with a `cfg` per platform:
  `GlobalMemoryStatusEx` through `extern "system"` on Windows (the same
  declaration `crates/cli/src/capacity.rs` uses, so no new dependency),
  `sysconf` on Linux, `None` elsewhere. The cache budget is
  `ram * HOST_CACHE_RAM_PERCENT / 100`, or 1 GiB when the probe fails.
  The probe lives in `render` rather than being lifted out of `cli`,
  because `render` cannot depend on `cli` and `cli` keeps its own copy
  for its own report; unifying the two is a follow-up.
- **One construction path.** `new` takes a `PageResidencyOptions` and
  the seven-argument form delegates to it with defaults. The bench and
  tests use `new` as before; `with_host_cache_bytes` on the options sets
  the override.
- **The mesher call count is a test-only counter.** `PageResidencySession`
  carries `#[cfg(test)] mesh_calls: Cell<u64>` incremented in the mesh
  branch. It is not in `RenderStatistics`, which is a public DTO.

## Components

| Component | File | Change |
| --- | --- | --- |
| `HostCache` | `crates/render/src/rasterizer/gpu/residency_cache.rs` (new) | LRU map, byte budget, `take`/`insert`, `bytes`, `len`; unit tests |
| Host RAM probe | `crates/render/src/rasterizer/gpu/host_memory.rs` (new) | `host_ram_bytes()` with platform `cfg`; one test: returns `Some` on Windows/Linux CI hosts |
| Records shared | `residency_encode.rs` | `PageRecords::record_bytes()`; `Arc<PageRecords>` in `CachedPage` |
| Session | `residency.rs` | `PageResidencyOptions`, `host_cache` field, hit/miss branch in the load loop, insert in `evict_page`, lighting guard, `host_cache_*` counters on `RenderStatistics` |
| Statistics | `crates/render/src/rasterizer.rs` (where `RenderStatistics` lives) | `host_cache_hits`, `host_cache_misses`, `host_cache_bytes` |
| Tests | `crates/render/tests/gpu.rs` | revisit test with the mesh counter; lighting refusal; zero-budget control; parity unchanged |
| Bench | `crates/cli/examples/page_residency_bench.rs` | cache stats; a revisit pass that returns to the load camera and reports `revisitMs` |
| Docs | `docs/performance-interactive.md`, `tasks/todo.md` | "Host cache" row |

## Order

1. `residency_cache.rs` and `host_memory.rs` with unit tests. Gate:
   `cargo test -p blockscope-render --features gpu --lib residency_cache`
   and `host_memory`; nothing else changes.
2. Session wiring: `PageRecords::record_bytes`, `Arc` in `CachedPage`,
   hit/miss on load, insert on evict, counters. Gate: every GPU test
   passes byte-identically; the revisit test shows 100 mesh calls.
3. Lighting guard and zero-budget control test. Gate: both pass; the
   supersample test is unchanged.
4. `PageResidencyOptions` builder, bench revisit pass, `000003` and
   `000001` rows, docs.

Steps are sequential. Step 2 is the one that changes the load path; step
4 is the one that changes the public surface.

## Risks

- **`Arc<PageRecords>` keeps the records alive while the page is
  resident.** That is host memory the session did not hold before: the
  records of every resident page are now on the host as well as in the
  arenas. On `000001` at 406 pages that is about 1.2 GB of host memory on
  top of the cache budget. Acceptable on a 48 GB host; the bench reports
  `hostRecordsBytes` so it is visible, and a follow-up can drop the
  resident copy and keep only the cached one if a small host needs it.
- **Two `Arc` clones of one `PageRecords` in the cache and a resident
  page.** `insert` on eviction happens after `pages.remove`, so the page
  is gone and the cache holds the only strong reference. A hit in the
  same frame as an eviction of the same origin cannot happen: eviction is
  driven by "not desired", a hit by "desired and not resident".
- **Lighting guard breaks a caller that changes lighting per frame.** No
  such caller exists in the tree; `serve` and the bench build options
  once. The guard is an error, not a silent wrong image, which is the
  point.
- **Probe mismatch between `render` and `cli`.** Two declarations of
  `GlobalMemoryStatusEx`. Recorded; unification is a follow-up.
- **Stale binary after `.wgsl` edits.** Not applicable.

## Verification

```bash
cargo test -p blockscope-render --features gpu --lib residency_cache
cargo test -p blockscope-render --features gpu --lib host_memory
cargo test -p blockscope-render --features gpu --test gpu gpu_page_residency
cargo test -p blockscope-render --features gpu --test gpu
cargo fmt --all --check
cargo clippy --workspace --all-targets --features blockscope-render/gpu,blockscope-cli/gpu -- -D warnings
cargo run --release -p blockscope-cli --features gpu --example page_residency_bench -- \
  D:/vscodeProj/Blockscope/fixtures/private/000003.litematic \
  D:/vscodeProj/Blockscope/fixtures/private/texture/26.2-Fabric.jar 1280 720 4 512 200
```

# Spec: Residency Retains Pages Under Budget Only

**Status:** draft for review
**Date:** 2026-12-04
**Parent:** `tasks/interactive-framerate-layers-spec.md`, "Layer 3: Residency".
Follows `tasks/residency-host-cache-spec.md`.

## Objective

`PageResidencySession::prepare_pages` evicts every resident page the
camera does not currently want, before it loads anything. On a scene
whose budget holds the whole mesh, a camera move therefore throws away
pages that fit and then reloads them when the camera comes back. The
image fills in over several frames, which reads as the render breaking
apart.

Measured on a 100-page scene whose budget holds all 100 pages: zooming
from 1x to 8x evicts 68 pages and leaves 32 resident; returning to 1x
takes three frames to put the 68 back, 32 per frame. Nothing about the
budget required any of that.

The eviction should be driven by the budget, not by the viewport. A
page that leaves the view stays resident while the budget allows it,
and is evicted only when a page the camera wants needs its bytes.

Who benefits: anyone moving a camera on a scene that fits in the
budget, which is every ordinary build. On `四边形大宗` (24 pages, 18 MB)
and `000003` (1,952 pages, 16 MB) a camera move would then cost no
eviction and no reload at all.

Success looks like: on a scene whose budget holds every page, a camera
move evicts nothing and returning costs one frame with no reload; the
image at a camera is byte-identical to the session before this slice;
a budget-bound scene still loads the pages the camera wants, and never
evicts a page the camera wants.

## Scope

### Retention

- `CachedPage` gains `last_wanted: u64`, the frame counter at which the
  page was last in the desired set.
- `prepare_pages` stops evicting the pages outside `desired`. It stamps
  every resident page that is in `desired` with the current frame.
- Eviction happens only when the loader needs bytes for a page the
  camera wants and the budget is full. The victim is the resident page
  with the lowest `last_wanted` that is **not** in the current desired
  set. A page the camera wants is never evicted, so the loader still
  stops at the first wanted page it cannot fit, as today.
- `max_pages` is enforced the same way: when the page count is at the
  cap, evict one non-desired page before loading.
- When every resident page is desired and the budget is full, the
  loader stops. That is the existing "stop at the first page that does
  not fit" rule, now with eviction allowed first.

### Drawing

- A resident page is submitted only when `page_visible` says it can
  intersect the viewport **and** the frame's page cull does not list it
  as occluded. This keeps the GPU savings the viewport and occlusion
  work bought: on `000003` the 8,661 occluded pages stay out of the
  draw list while staying in memory.
- The opaque and translucent layers both apply the rule.

### Statistics and tests

- `evicted_pages` now counts budget evictions only. Its meaning
  changes; `todo.md` and `docs/performance-interactive.md` are updated.
- `missing_pages` keeps its invariant: wanted minus resident-and-wanted
  minus loaded this frame.
- `gpu_page_residency_evicts_outside_the_camera` and
  `gpu_page_residency_eviction_frees_the_class_for_the_next_page` are
  rewritten: a camera move no longer evicts, so they assert retention
  and the class free list under budget pressure instead.
- The host-cache revisit tests are rewritten to create eviction by
  budget pressure rather than by moving the camera, which is the honest
  way to exercise the cache and no longer happens on a camera move.

### Non-goals

- Prefetch: loading pages the camera has not asked for. With retention
  the common case needs no prefetch; a scene larger than the budget
  still does, and that is its own slice.
- Changing the desired set, the selection cache, or the load order.
- Changing the budget clamp or the arena growth.
- Translucent layer: `tasks/residency-translucent-layer-spec.md`.

## Commands

```bash
cargo test -p blockscope-render --features gpu --lib residency
cargo test -p blockscope-render --features gpu --test gpu gpu_page_residency
cargo test -p blockscope-render --features gpu --test gpu
cargo fmt --all --check
cargo clippy --workspace --all-targets --features blockscope-render/gpu,blockscope-cli/gpu -- -D warnings
cargo run --release -p blockscope-cli --features gpu --example page_residency_bench -- \
  D:/vscodeProj/Blockscope/fixtures/private/四边形大宗.litematic \
  D:/vscodeProj/Blockscope/fixtures/private/texture/26.2-Fabric.jar 1280 720 1 512 200
```

## Project Structure

```
crates/render/src/rasterizer/gpu/residency.rs   → last_wanted stamp, LRU eviction, draw filter
crates/render/tests/gpu.rs                      → retention and budget-eviction tests, rewritten revisit tests
docs/performance-interactive.md                 → what eviction means now, the 68-page row
tasks/todo.md                                   → tick, record the before/after
```

## Code Style

Rust, `rustfmt`, 4 spaces, max width 100. `//` comments explain intent.

```rust
// Example: the loader making room for a wanted page.
while self.bytes.saturating_add(needed) > self.max_bytes {
    let Some(victim) = self.least_recently_wanted_outside(desired_set) else {
        break; // everything resident is wanted; stop here
    };
    self.evict_page(victim);
}
```

## Testing Strategy

- GPU integration tests in `crates/render/tests/gpu.rs`, skipping on
  `BACKEND_UNAVAILABLE`:
  1. A 100-page scene with a budget for 100 pages: zoom 1 to 8 and
     back evicts 0 pages, `resident_pages` stays 100, and the return
     takes one frame. This is the test that fails today with 68
     evictions and three frames.
  2. The same scene with a budget for 40 pages: at zoom 8 the resident
     set is the 32 wanted pages plus the 8 most recently wanted of the
     rest, `evicted_pages` is non-zero, and every evicted page was not
     wanted at the time.
  3. Never evict a wanted page: with a budget smaller than the wanted
     set, the resident pages are all wanted, `missing_pages` is the
     shortfall, and `evicted_pages` is 0 while the camera holds still.
  4. Draw filter: at zoom 8 on a sealed cavity scene, the occluded
     pages stay resident but are not submitted, so `visible_quads`
     matches the count from the session before this slice.
  5. Parity: the image at a camera is byte-identical to the flat
     session, after a move away and back.
  6. The rewritten host-cache test: a budget that forces eviction
     populates the cache, and a revisit after the budget is raised is
     served from it.
- Measurement gate: the `四边形大宗` and `000003` rows before and
  after, with the bench.

## Boundaries

- Always: byte parity at every tested camera; never evict a page the
  camera wants; the draw filter keeps the occlusion savings; the
  numbers go in the doc with the command.
- Ask first: evicting a wanted page under pressure; a second eviction
  policy (cost-aware, size-aware).
- Never: change the image at a given camera; evict for being
  off-screen; let retention exceed `max_bytes` or `max_pages`.

## Success Criteria

- On a scene whose budget holds every page, a camera move away and back
  evicts nothing and costs one frame. **Measured:** the 68 evictions
  and three frames above become 0 and 1.
- `四边形大宗` and `000003` at their default budgets: zero evictions
  across a zoom sweep, and the bench's `evictedPages` reads 0.
- A budget-bound scene (`000001` at 512 MB) keeps the same resident
  count and frame time within noise, because its eviction was already
  budget-driven.
- Every existing GPU test passes, with the three eviction tests
  rewritten as described.

## Open Questions

- Whether `last_wanted` should be a frame counter or a wall-clock
  stamp. A frame counter is deterministic and matches the selection
  cache's determinism; wall-clock would let a page expire while the
  camera is still. Default: frame counter.
- Whether a page that has never been wanted since load should be
  evictable before one that was. Its stamp is the load frame, so it
  ranks as "wanted at load" and loses to nothing that was wanted more
  recently. That seems right; noted so it is a decision, not an
  accident.
- Whether the loader should evict *several* pages to fit one large
  page. Evicting one at a time until the wanted page fits is the
  simple rule; a page larger than the whole budget then loops until
  nothing is left to evict, which the "everything resident is wanted"
  break stops. Default: one at a time.

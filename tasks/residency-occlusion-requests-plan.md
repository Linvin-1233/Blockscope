# Plan: Residency Occlusion-Guided Page Requests

Spec: `tasks/residency-occlusion-requests-spec.md`

## Overview

`PageResidencySession::desired_pages` ranks every occupied page that passes
the viewport test by distance to the camera target and never asks whether the
page is visible. This slice builds the layer 2 `PageGraph` inside the residency
session and filters `desired_pages` through the same occlusion search
`GpuFrameSession` already runs, so hidden pages are never meshed, uploaded, or
charged against the budget. The root-selection logic moves from `frame.rs`
into `cull.rs` so both sessions share one implementation.

## Architecture Decisions

- **One graph builder, one search, two callers.** `GpuFrameSession::cull_pages`
  keeps its frustum set over `mesh_pages`; the residency session keeps its
  frustum set over `all_pages`. Only the root selection (`entry_pages` +
  camera page + `depth_span`) is shared, as a free function in `cull.rs`
  taking `(graph, camera, forward, target, bounds, frustum)`. Neither caller
  gives up its own page universe.
- **Filter after ranking.** `desired_pages` keeps its distance order and
  drops occluded pages with `retain`, so the ranking that decides which page
  gets the last slot is unchanged. The ranking still runs over the frustum
  set, so `desired.len()` before the filter is the frustum count.
- **Counters are frame-scoped, not session-scoped.** `pages_total` is the
  number of drawable pages (`all_pages.len()`), `pages_frustum` the viewport
  set, `pages_occluded` the frustum set minus the search's visible set, and
  `pages_drawn` what the frame actually submitted. They are computed in
  `prepare_pages` and stored on the session for `draw_frame` to report, so a
  converged frame still reports them even when no page is loaded.
- **`missing_pages` keeps its "wanted but not resident" meaning.** A page the
  search rejected is reported under `pages_occluded`, never under
  `missing_pages`, so the bench's stall detection converges.
- **Auto-fit skips the search.** Same rule as `GpuFrameSession`: no target and
  no zoom means every frustum page is desired.

## Components

| Component | File | Change |
| --- | --- | --- |
| Shared root selection | `crates/render/src/rasterizer/gpu/cull.rs` | `pub(super) fn page_cull(graph, camera, forward, target, bounds, frustum_pages, total) -> PageCull` that returns the auto-fit short-circuit, picks roots, runs `visible_pages`, and keeps unknown pages |
| Frame session | `crates/render/src/rasterizer/gpu/frame.rs` | `cull_pages` builds the frustum set then delegates to `cull::page_cull`; `depth_span` moves to `cull.rs` |
| Residency graph | `crates/render/src/rasterizer/gpu/residency.rs` | `page_graph: Option<PageGraph>` built in `new`; `desired_pages` returns `(desired, PageCull)`; `prepare_pages` stores the cull; `draw_frame` fills the four counters |
| Bench | `crates/cli/examples/page_residency_bench.rs` | Print `pagesTotal`, `pagesFrustum`, `pagesOccluded`, `pagesDrawn` |
| Tests | `crates/render/src/rasterizer/gpu/cull.rs`, `crates/render/tests/gpu.rs` | Root-selection unit test; residency parity and counter tests on `sealed_cavity_scene` |
| Docs | `docs/performance-interactive.md`, `tasks/todo.md` | Before/after on `000001`; tick the follow-up |

## Order

1. Shared helper + frame session refactor. Gate: `cargo test -p
   blockscope-render --features gpu --test gpu gpu_occlusion` is unchanged
   (same counters, byte parity), and the new unit test passes. No behavior
   change; this step only moves code.
2. Residency filter + counters. Gate: the three new residency tests pass and
   `gpu_page_residency_matches_the_full_mesh` is still byte-identical on
   `four_page_scene`.
3. Bench output + `000001` measurement + docs.

Steps 1 and 2 are sequential: 2 calls the helper 1 extracts. Step 3 depends
on 2 for the counters. Nothing here is parallelizable without merging first.

## Risks

- **Residency frustum uses `page_visible`, frame uses `region_visible`.** The
  residency test adds a 3-block margin for overhanging geometry. The search
  requires an intersects-viewport predicate; the margin only widens it, so it
  is safe. Both are computed on the same camera; the parity test is the gate.
- **Graph costs one pass over every block at `new`.** On `000001` that is 9.4M
  blocks through `collect_region`, measured in layer 2 as part of the frame
  session's setup. The residency bench reports `loadMs`; it includes this and
  the before/after row records the delta.
- **Camera page root when the camera is inside solid geometry.** Same
  conservative rule as the frame session: the camera page is added as a root
  when occupied. The orthographic image never shows a sealed far side, so
  this costs one page at most.
- **Stale binary after `.wgsl` edits.** Not applicable: no shader edits.

## Verification

```bash
cargo test -p blockscope-render --lib cull
cargo test -p blockscope-render --features gpu --test gpu gpu_page_residency
cargo test -p blockscope-render --features gpu --test gpu gpu_occlusion
cargo test -p blockscope-render --features gpu --test gpu
cargo fmt --all --check
cargo clippy --workspace --all-targets --features blockscope-render/gpu,blockscope-cli/gpu -- -D warnings
cargo run --release -p blockscope-cli --features gpu --example page_residency_bench -- \
  D:/vscodeProj/Blockscope/fixtures/private/000001.litematic \
  D:/vscodeProj/Blockscope/fixtures/private/texture/26.2-Fabric.jar 1280 720 4 512 200
```

# Spec: Residency Occlusion-Guided Page Requests

**Status:** draft for review
**Date:** 2026-11-29
**Parent:** `tasks/interactive-framerate-layers-spec.md`, section "Layer 3",
follow-up "Feed the occlusion set into layer 3's `desired_pages` so hidden
pages are never requested".

## Objective

`PageResidencySession` requests every occupied page that passes the viewport
test, then ranks them by distance to the camera target. It never asks whether
a page can actually be seen. On `000001` (a 211^3 solid material catalog,
99.987% non-air) a 4x zoom wants 1,524 pages, and most of them sit behind the
cube's own outer shell. Each one is meshed, encoded, uploaded, and charged
1.125 MB of budget, evicting pages the camera does see.

Layer 2 already built the answer: `cull::PageGraph` records which page faces
are opaque walls and `visible_pages` runs a breadth-first search from the
faces the camera looks into. `GpuFrameSession` uses it to skip whole regions.
This slice connects the same graph to the residency session so that a page the
search rejects is never requested, never meshed, and never charged.

Who benefits: anyone opening a solid or enclosed build at a zoomed camera on
a card whose working set is smaller than the whole mesh.

Success looks like: on a sealed 5x5x5-page cavity at 4x zoom, the loader stops
requesting the 27 interior pages; on `000001` at 720p / 4x / 512 MB the
resident set fills with pages that are drawn, and the image at a static camera
is byte-identical to the residency session before this change.

## Scope

- Build a `PageGraph` once in `PageResidencySession::new`, with the same
  predicate `GpuFrameSession` uses (`cull::opaque_full_cube_predicate`).
- In `desired_pages`, after the viewport filter, run the same search
  `GpuFrameSession::page_cull` runs: entry pages from the camera's forward
  vector restricted to the viewport, the camera page as a conservative root,
  `visible_pages` across open faces. Drop every occupied page the search did
  not reach. Pages the graph does not know (entity geometry) stay desired.
- Skip the search on the auto-fit camera (no `camera_target` and no
  `camera_zoom`), exactly as `GpuFrameSession` does, so the whole scene stays
  requested.
- Report the counts: `pagesTotal`, `pagesFrustum`, `pagesOccluded`,
  `pagesDrawn` on the residency session's `RenderStatistics`, with the same
  meaning they have on `GpuFrameSession`.
- Factor the root selection (`entry_pages` + camera page + `depth_span`) out
  of `GpuFrameSession` into a `cull` helper both sessions call, so the two
  paths cannot drift.

### Non-goals

- Parallel page meshing. Separate slice.
- Variable slot sizing. Separate slice.
- Making compact WBOIT the default translucent path. Separate slice.
- A predicate derived from the textured catalog. That is layer 2's open
  follow-up; this slice inherits the color-catalog predicate and its limit.
- Occlusion of translucent pages. Translucency is layer 1's scope.
- Any change to the offline `render`, `animate`, `serve`, or CPU paths.

## Commands

```bash
cargo build -p blockscope-render --features gpu
cargo test -p blockscope-render --features gpu --test gpu gpu_page_residency
cargo test -p blockscope-render --features gpu --test gpu
cargo test -p blockscope-render --lib cull
cargo fmt --all --check
cargo clippy --workspace --all-targets --features blockscope-render/gpu,blockscope-cli/gpu -- -D warnings
cargo run --release -p blockscope-cli --features gpu --example page_residency_bench -- \
  D:/vscodeProj/Blockscope/fixtures/private/000001.litematic \
  D:/vscodeProj/Blockscope/fixtures/private/texture/26.2-Fabric.jar 1280 720 4 512 200
```

## Project Structure

```
crates/render/src/rasterizer/gpu/cull.rs         → PageGraph, PageCull, shared root selection
crates/render/src/rasterizer/gpu/residency.rs    → desired_pages filter, page counters, graph field
crates/render/src/rasterizer/gpu/frame.rs        → call the shared cull helper instead of its own copy
crates/render/tests/gpu.rs                       → residency parity and counter tests on sealed_cavity_scene
crates/cli/examples/page_residency_bench.rs      → print the four page counters
docs/performance-interactive.md                  → "Residency" section: before/after on 000001
tasks/todo.md                                    → tick the follow-up, record what was measured
```

## Code Style

Rust, `rustfmt`, 4 spaces, max width 100. Identifiers English; comments may
carry Chinese for domain intent but this module has been English-only and
should stay so. `//` comments explain intent.

```rust
// Example: the filter inside desired_pages, after the viewport pass.
let Some(cull) = &cull else {
    return ranked;
};
candidates.retain(|(origin, _)| !cull.is_occluded(*origin));
```

## Testing Strategy

- Unit tests in `cull.rs` already pin the search. Add one for the extracted
  root-selection helper: a camera inside a solid page adds that page as a
  root; a camera outside every page adds none.
- GPU integration tests in `crates/render/tests/gpu.rs`, all skipping on
  `BACKEND_UNAVAILABLE` like the existing ones:
  1. `sealed_cavity_scene` at 4x zoom: the residency session converges with
     `pages_occluded == 27`, `missing_pages == 0`, and `resident_pages ==
     pages_drawn`. Before this change the loader tries to make all 125 pages
     resident.
  2. Same scene, same camera: the residency image is byte-identical to the
     flat `GpuFrameSession::new` image. This is the parity gate.
  3. Same scene, auto-fit: `pages_occluded == 0` and every frustum page is
     desired, so the existing `gpu_page_residency_matches_the_full_mesh`
     behavior on `four_page_scene` is unchanged.
  4. `000001` bench: `desiredPages` and `missingPages` drop; the numbers go
     into `docs/performance-interactive.md` with the command that produced
     them.

## Boundaries

- Always: byte parity against the unfiltered path at the same camera; a
  counter for every page state; a bench row before claiming a frame-rate
  change; `tasks/todo.md` updated.
- Ask first: changing `RenderStatistics` field semantics that `serve` or the
  supervisor protocol already serialize; changing the opaque-cube predicate.
- Never: copy Sodium code; change the image at a given camera; request a page
  the search rejected; claim a frame rate without the bench output.

## Success Criteria

- On `sealed_cavity_scene` at 4x zoom the residency session never requests
  the 27 interior pages, converges with `missing_pages == 0`, and its image
  is byte-identical to the flat session.
- On `000001` textured, 720p, 4x zoom, 512 MB: `desiredPages` falls from
  1,524, and the resident set at steady state draws every desired page that
  fits or reports the exact shortfall. The exact counts are recorded, not
  predicted here.
- Auto-fit behavior is unchanged: every frustum page is desired.
- The existing 33 GPU tests pass unchanged.

## Open Questions

- Should the residency session also skip the search when the whole scene fits
  the budget, since then nothing is evicted and the filter only saves mesh
  time? `GpuFrameSession` has no budget concept so there is no precedent.
  Default for this slice: always run it when the camera is not auto-fit; the
  search is measured as cheap (13,824 pages inside the frame's CPU time).
- `missing_pages` semantics: with this change it counts only pages the search
  kept. A page rejected by the search is reported under `pages_occluded`
  instead. Is that the right contract for the bench's stall detection, or
  should the bench see both numbers separately? Default: both are reported,
  and `missing_pages` keeps its "wanted but not resident" meaning.

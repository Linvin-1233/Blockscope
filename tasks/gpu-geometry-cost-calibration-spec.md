# Spec: GPU Geometry-Cost Calibration

**Status:** draft for review, revision 2. Measurement only: no renderer
behaviour changes to any draw path, no image changes, no new CLI subcommand.
**Date:** 2026-12-04
**Companion to:** `tasks/cost-attribution-diagnostic-spec.md`. The two answer
different questions and are designed in parallel:
- the diagnostic asks **which geometry could be removed**;
- this spec asks **what the GPU actually pays for the geometry that is
  submitted**.

Neither feeds the other's model. No diagnostic result is substituted into a GPU
cost model, and no GPU cost is used to choose a culling strategy.
**Revision 2 changes:** the draw-call probe moves from `crates/render/tests/gpu.rs`
to a unit test inside `src/`. Revision 1 put it in an integration test, which
cannot work: Cargo builds each file in `tests/` as its own crate, so it sees
only `pub` items, and `backend::shared_context()` is `pub(super)`.

## Objective

Replace the "predicted GPU ms" column in the diagnostic with measurements, and
establish **over what range of submitted geometry the conversion from counts to
milliseconds is valid at all**.

The docs currently support two incompatible claims about the same card:
`tasks/3d-interactive-engine-feasibility.md` derives a 300M triangles-per-second
throughput, and the residency rows in `docs/performance-interactive.md` imply
3.7 ms per million quads between the 512 MB and 1024 MB budgets and 8.1 ms per
million between 1024 MB and 2048 MB. A single coefficient cannot reconcile
those, so this spec does not produce one.

## What Is Fixed, What Varies

Every sub-experiment holds all but one variable:

| Variable | Held fixed in |
| --- | --- |
| Renderer path | all |
| Camera (yaw, elevation, zoom, target) | A, B, C, D |
| Resolution | A, C, D |
| Material set | A, B, C |
| Submitted geometry | B, C, D |

## Sub-Experiments

### A. Geometry budget sweep

Fixed camera, fixed 1280x720, fixed material set. Vary only the page budget:
128, 256, 512, 768, 1024, and the effective cap.

Per row: resident pages, submitted quads, draw calls, `vertex_buffer_binds`,
GPU opaque p50 and p95, GPU frame p50 and p95, wall p50 and p95, and
`gpu_time_source`.

**The measurable range is a result, not an assumption.** On the 4 GB reference
card the budget is clamped to roughly 1,403 MB, so the sweep tops out near 406
resident pages and about 9.4M submitted quads. Anything above that cannot be
measured on this host. The report states the range it covered in submitted
quads, and where a diagnostic scenario falls outside that range the report says
so and **refuses to extrapolate**. A scenario at 40M submitted quads is not
predicted from a curve fitted below 10M.

### B. Resolution sweep at fixed geometry

Fixed camera, fixed budget, fixed material set. Vary resolution: 640x360,
1280x720, 1920x1080, 2560x1440.

This is what turns "vertex-bound" from an assertion into a measurement. If GPU
time is flat across a 16x change in pixel count, the path is vertex-bound; if
it scales, the fill share is real and the diagnostic's sub-pixel section (H5)
means something different than the docs assume.

### C. Draw-call cost

The diagnostic's block-granularity row trades triangles for draw calls, and
nothing in the repo prices a draw call on this backend. A synthetic probe
issues `n` draws of one fixed small instance range against one bound vertex
buffer, so total submitted geometry stays constant while `n` varies over
1, 10^2, 10^3, 10^4, 10^5, 10^6.

Per row: `n`, total submitted quads, GPU frame p50 and p95, and the derived
per-draw cost. This isolates submission overhead from geometry cost, which no
scene-based measurement can do because the two always move together.

**Implementation route: a `#[ignore]`d unit test inside `src/`.** It cannot be
an integration test, and the reason is a Rust visibility rule rather than a
preference:

| Unit | Sees `pub(super)` / `pub(crate)` of the render crate? |
| --- | --- |
| `#[cfg(test)] mod tests` inside `src/` | yes, it is part of the library crate |
| `crates/render/tests/*.rs` | no, each file is a separate crate linking the library externally |

The probe needs `backend::shared_context()`, which is `pub(super)` in
`gpu/backend.rs`, plus the compact pipelines and the region uniform layout.
`crates/render/tests/gpu.rs` demonstrates the constraint: it imports only
`blockscope_render::{...}` and could not obtain a `GpuContext` at all. So the
probe lives beside the pipelines it drives, in
`crates/render/src/rasterizer/gpu/` as a `#[cfg(test)]` module, and runs with
`--lib`.

A public probe entry point would also work and would be easier to script, but it
widens the crate's shipped API for a benchmark, so it is not the default. That
choice is open question 1.

### D. Material set at matched geometry

Colour catalogue against the client jar. Run on `000003`, where colour and
textured geometry should match, and on `000001` at a matched budget, where the
submitted quad counts differ and the report prints both so the comparison is
read with its caveat.

This separates the cost of the 92-byte fallback record and of texture sampling
from the cost of geometry.

### Control

`000003` at 512 MB: 4,232 of 4,232 pages resident, 15 ms per frame, every edge
in place. It is the scene where the residency path is complete, so it is the
row that says the pipeline is healthy when the stress scenes are not.

## Reporting Rules

- **Measured ranges at each scale, not a coefficient.** Every row carries its
  own p50 and p95.
- **Per-interval slopes only.** A slope between adjacent budget rows is a
  description of that interval. A single regression across the whole range is
  explicitly rejected, because the two slopes already in the docs differ by 2.2x
  and a global fit would hide exactly that.
- **No extrapolation past the measured range**, in either direction.
- **Translucency is out of scope.** `PageResidencySession` draws no translucent
  geometry (`encode_page` skips it), so this calibration prices the opaque and
  cutout path only. Pricing the translucent pass needs the residency translucent
  layer first, and that is a separate slice.

## Prerequisites

Two gaps in the residency session block this work; both are small and both are
worth closing on their own.

1. **GPU timestamps in `PageResidencySession`.** The session has no
   `FrameTimer`, so it reports CPU stage times only; `GpuFrameSession` already
   has one with four slots and a `wall_clock` fallback. Mirror that shape and
   surface `gpu_opaque_us`, `gpu_frame_us`, and `gpu_time_source` in
   `RenderStatistics`. Gate: existing GPU tests plus a new test that the fields
   are populated on a real frame.
2. **A draw-call counter.** The residency statistics report
   `vertex_buffer_binds` but not how many draws were issued, so sub-experiment
   A cannot report the draw-call column the diagnostic's ladder needs. Add
   `draw_calls`. Gate: a test that a known scene reports the expected count.

Both prerequisites are reachable from `PageResidencySession`'s own
`#[cfg(test)] mod tests` in `residency.rs`, which already exists.

## Commands

```bash
# Prerequisites
cargo test -p blockscope-render --features gpu --test gpu
cargo test -p blockscope-render --features gpu --lib
cargo clippy --workspace --all-targets \
  --features blockscope-render/gpu,blockscope-cli/gpu -- -D warnings

# A and B, one budget or one resolution per run
cargo run --release -p blockscope-cli --features gpu \
  --example page_residency_bench -- \
  fixtures/private/000001.litematic fixtures/private/texture/26.2-Fabric.jar \
  1280 720 4 512 60

# C: a unit test, run alone so timing is not contended
cargo test -p blockscope-render --features gpu --lib \
  draw_call_probe -- --ignored --test-threads=1 --nocapture

# D, colour against jar
cargo run --release -p blockscope-cli --features gpu \
  --example page_residency_bench -- \
  fixtures/private/000003.litematic fixtures/private/texture/26.2-Fabric.jar \
  1280 720 1 512 60

# Gate
cargo test --workspace
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
```

## Project Structure

```text
crates/render/src/rasterizer/gpu/residency.rs   FrameTimer, draw-call counter
crates/render/src/rasterizer/gpu/draw_probe.rs  new: #[cfg(test)] draw-call probe
crates/render/src/rasterizer.rs                 statistics fields
crates/cli/examples/page_residency_bench.rs     report the new columns
docs/performance-interactive.md                 new subsection with the rows
tasks/todo.md                                   task list
```

## Code Style

Rust, `rustfmt`, 4 spaces, `snake_case`, `PascalCase` types, max width 100,
`//` comments that explain intent, no emoji, files under 800 lines.

```rust
// A slope describes one interval. It is not a coefficient for the path: the
// 512/1024 MB and 1024/2048 MB intervals already differ by 2.2x on this host.
let slope_ms_per_million = (right.gpu_frame_p50 - left.gpu_frame_p50)
    / (right.submitted_quads - left.submitted_quads).max(1) as f64
    * 1e6;
```

## Testing Strategy

- A test that the residency session populates `gpu_opaque_us`,
  `gpu_frame_us`, and `gpu_time_source` on a real frame, with
  `gpu_time_source` either `timestamp` or `wall_clock`.
- A test that `draw_calls` equals the expected count on a scene with a known
  page and face-group layout.
- A test that the draw-call probe's total submitted quads stay constant while
  `n` varies, which is what makes the probe measure submission cost rather than
  geometry cost.
- Existing GPU parity tests unchanged: neither prerequisite may change an
  image.

## Boundaries

- **Always:** every row records the command that produced it; p50 and p95
  together; the measurable range is stated; the report names what it cannot
  measure.
- **Ask first:** any public probe entry point; measuring above the card's
  budget cap; changing the default of any existing bench.
- **Never:** publish a single triangles-per-millisecond coefficient; extrapolate
  past the measured range; feed a diagnostic result into a GPU cost model or
  the reverse; change a draw path or an image; claim a frame rate for a scene
  this spec did not measure; put a probe that needs GPU internals in
  `crates/render/tests/`, where it cannot compile.

## Success Criteria

- Sub-experiment A covers at least five budgets with GPU timestamps, and the
  report states its range in submitted quads.
- Sub-experiment B shows whether GPU time moves with resolution at fixed
  geometry, so "vertex-bound" is measured.
- Sub-experiment C prices draws from 1 to 10^6 at constant submitted geometry,
  from a unit test that compiles without any new public item.
- The report contains no global coefficient. Slopes, if given, are
  per-interval and labelled with the interval they describe.
- Where a diagnostic scenario falls outside the measured range, the report names
  it and refuses to predict it.
- The rows land in `docs/performance-interactive.md` with their commands.

## Open Questions

1. Should the draw-call probe stay a `#[ignore]`d unit test, as specified, or
   become a public probe entry point like `gpu_adapter_info`? The unit test
   adds no public API and is run with `--lib`; the probe is easier to script
   and widens the shipped surface for a benchmark.
2. Is a second host with a larger card available? Without one, everything above
   about 9.4M submitted quads stays unmeasured, and the diagnostic's
   page-granularity scenarios live there.
3. Should sub-experiment A also run at 4x zoom and at auto-fit, or is one
   camera enough to establish the curve? Two cameras would show whether the
   relationship depends on the frustum's page mix.

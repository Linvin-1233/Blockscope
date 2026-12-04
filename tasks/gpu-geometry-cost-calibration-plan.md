# Implementation Plan: GPU Geometry-Cost Calibration

**Status:** Proposed
**Date:** 2026-12-04
**Spec:** `tasks/gpu-geometry-cost-calibration-spec.md` (revision 2)
**Companion plan:** `tasks/cost-attribution-diagnostic-plan.md`. The two are
independent and can run in parallel; neither feeds the other's model.

## Overview

Measure what the GPU actually pays per unit of submitted geometry in this
pipeline, so the diagnostic's counts can be read against measured ranges rather
than against a single invented coefficient. Two prerequisites close real gaps in
`PageResidencySession`; three sub-experiments produce the rows.

## Architecture Decisions

- **No universal coefficient.** Every row carries its own p50 and p95. Slopes
  are per-interval and labelled with the interval. A global regression is
  rejected, because the two slopes already in the docs differ by 2.2x.
- **The draw-call probe is a unit test inside `src/`.** An integration test in
  `tests/` is a separate crate and cannot reach `backend::shared_context()`,
  which is `pub(super)`. The probe lives beside the pipelines it drives and runs
  with `--lib`.
- **No public probe entry point.** A benchmark does not justify widening the
  shipped API. The alternative is recorded as an open question.
- **Geometry is held constant while draws vary** in the probe. That invariant is
  what makes it measure submission cost rather than geometry cost, and a test
  pins it.
- **The measurable range is a reported result.** The 4 GB card's budget cap
  bounds the sweep near 9.4M submitted quads; the report states the range and
  refuses to extrapolate past it.

## Dependency Graph

```text
G1 FrameTimer in residency ──┬── G3 draw-call probe
                             |
G2 draw_calls counter ───────┴── G4 bench columns ── G5 run and record
```

## Task List

### Phase 1: Prerequisites

- [ ] **G1: GPU timestamps in `PageResidencySession`.** Mirror `frame.rs`'s
  `FrameTimer` shape and surface `gpu_opaque_us`, `gpu_frame_us`, and
  `gpu_time_source` in `RenderStatistics`.
  - Acceptance: the fields are populated on a real frame; `gpu_time_source` is
    `timestamp` or `wall_clock`; no image changes.
  - Verify: `cargo test -p blockscope-render --features gpu --lib`;
    `cargo test -p blockscope-render --features gpu --test gpu`.
  - Dependencies: none.
  - Files: `crates/render/src/rasterizer/gpu/residency.rs`,
    `crates/render/src/rasterizer.rs`.
  - Scope: M.

- [ ] **G2: draw-call counter.** Count draws issued per frame and surface
  `draw_calls` in `RenderStatistics`.
  - Acceptance: a scene with a known page and face-group layout reports the
    expected count; `vertex_buffer_binds` is unchanged.
  - Verify: `cargo test -p blockscope-render --features gpu --lib`.
  - Dependencies: none.
  - Files: `crates/render/src/rasterizer/gpu/residency.rs`,
    `crates/render/src/rasterizer.rs`.
  - Scope: S.

### Checkpoint: Prerequisites

- [ ] Both fields populate on a real frame.
- [ ] Every existing GPU parity test still passes; no image changed.
- [ ] The residency session now reports GPU time, which it never did before.

### Phase 2: Probe and bench columns

- [ ] **G3: draw-call probe.** A `#[cfg(test)]` module in
  `gpu/draw_probe.rs` that issues `n` draws of one fixed small instance range
  against one bound vertex buffer, for `n` in {1, 10^2, 10^3, 10^4, 10^5,
  10^6}, reporting GPU frame p50 and p95 per row.
  - Acceptance: total submitted quads stay constant across every `n`, pinned by
    a test; the probe is `#[cfg(test)]` only and does not appear in a non-test
    build.
  - Verify: `cargo test -p blockscope-render --features gpu --lib
    draw_call_probe -- --ignored --test-threads=1 --nocapture`;
    `cargo build --release -p blockscope-render --features gpu`.
  - Dependencies: G1.
  - Files: `crates/render/src/rasterizer/gpu/draw_probe.rs`,
    `crates/render/src/rasterizer/gpu/mod.rs`.
  - Scope: M.

- [ ] **G4: bench report columns.** Extend `page_residency_bench` to print the
  columns sub-experiments A and B need: resident pages, submitted quads, draw
  calls, `vertex_buffer_binds`, GPU opaque p50/p95, GPU frame p50/p95, wall
  p50/p95, and `gpu_time_source`.
  - Acceptance: a budget sweep and a resolution sweep can both be read from the
    JSON without post-processing.
  - Verify: `cargo run --release -p blockscope-cli --features gpu
    --example page_residency_bench -- fixtures/private/000001.litematic
    fixtures/private/texture/26.2-Fabric.jar 1280 720 4 512 60`.
  - Dependencies: G1, G2.
  - Files: `crates/cli/examples/page_residency_bench.rs`.
  - Scope: S.

### Checkpoint: Instrumentation

- [ ] The probe prices draws from 1 to 10^6 at constant geometry.
- [ ] The bench prints every column A and B need.
- [ ] `just check-gpu` is green.

### Phase 3: Measurement

- [ ] **G5: run A, B, C, D and the control; record the rows.** Budget sweep at
  128/256/512/768/1024 MB and the cap; resolution sweep at 640x360 through
  2560x1440; the draw-call probe; colour against jar on `000003` and `000001`;
  the `000003` control at 512 MB. Write the rows into
  `docs/performance-interactive.md` with the command that produced each.
  - Acceptance: at least five budgets carry GPU timestamps; the report states
    its measurable range in submitted quads; no global coefficient appears; any
    slope is per-interval and labelled; scenarios outside the range are named
    and not predicted.
  - Verify: the commands recorded beside each row; `just check` for the docs
    change.
  - Dependencies: G3, G4.
  - Files: `docs/performance-interactive.md`, `tasks/todo.md`.
  - Scope: S.

### Checkpoint: Complete

- [ ] "Vertex-bound" is measured rather than asserted.
- [ ] The diagnostic's "predicted GPU ms" column can be replaced or bounded by
      these rows.
- [ ] The report names what it could not measure.
- [ ] Ready for review.

## Parallelisation

- **Safe in parallel:** G1 and G2 with each other; the whole plan with every
  task in the companion plan.
- **Must be sequential:** G3 needs G1; G4 needs G1 and G2; G5 needs G3 and G4.
- **Needs coordination:** G1 and G2 both edit `residency.rs` and
  `rasterizer.rs`. Land G1 first, or split the statistics struct change so the
  two do not collide.

## Risks and Mitigations

| Risk | Impact | Mitigation |
| --- | --- | --- |
| An adapter has no `TIMESTAMP_QUERY` | GPU times fall back to wall clock | `gpu_time_source` is printed on every row, and the fallback is named |
| The budget cap bounds the sweep near 9.4M submitted quads | The diagnostic's page-granularity scenarios stay unmeasured | Report the range, refuse to extrapolate, keep the larger-card question open |
| The probe's constant-geometry invariant breaks | It measures geometry cost instead of submission cost | A test pins the invariant |
| A `#[cfg(test)]` probe leaks into a shipped build | Binary bloat or a compile error | Verify with a non-test release build in G3 |
| A slope is quoted as a coefficient | The same mistake the docs already made | The spec forbids it; rows carry p50 and p95 and intervals are labelled |
| Translucency is priced by accident | A wrong conclusion about the 24M translucent triangles | The residency session draws no translucent geometry; the report says so and excludes it |

## Open Questions

1. Should the probe stay an `#[ignore]`d unit test, as planned, or become a
   public entry point like `gpu_adapter_info`? The unit test adds no public API;
   the probe is easier to script.
2. Is a second host with a larger card available? Without one, everything above
   about 9.4M submitted quads stays unmeasured.
3. Should sub-experiment A run at both 4x zoom and auto-fit, or is one camera
   enough to establish the curve?

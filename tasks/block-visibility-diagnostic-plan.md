# Plan: Block-level visibility diagnostic

Spec: `tasks/block-visibility-diagnostic-spec.md`. Diagnostic only; no draw path
change. Tasks are ordered by dependency.

## Task 1: Generalise the footprint projection

- Acceptance: `Footprint::project` keeps its behaviour and delegates to a
  `project_bounds` that takes an offset and a local min/max, so a block cube
  can be projected with the same rule. No numeric change for pages.
- Verify: a unit test asserting that a page-sized cube projected through
  `project_bounds` equals the page's own footprint; existing cull and depth
  tests unchanged.
- Files: `crates/render/src/rasterizer/gpu/residency_depth.rs`.

## Task 2: Per-page block quad counts

- Acceptance: a diagnostic type builds, for one page's opaque records, a
  4,096-entry table of quads per block, and caches it by page origin. A compact
  record counts toward the block of its `origin` in 1/16 units; a fallback
  record toward the block of its minimum corner; both clamped into the page.
- Verify: a unit test on a synthetic page with known record positions.
- Files: new `crates/render/src/rasterizer/gpu/block_visibility.rs`.

## Task 3: Sampling, statistics and trace output

- Acceptance: for a set of pages and a depth-tile set, the diagnostic samples
  `BLOCKSCOPE_BLOCK_SAMPLE` blocks per page with a deterministic draw, projects
  each block cube, tests it against the tiles, and accumulates sampled blocks,
  visible blocks, sampled quads and visible quads. It times itself and prints
  one trace line per unit. Inert unless
  `BLOCKSCOPE_RESIDENCY_BLOCK_VISIBILITY=1`.
- Verify: a unit test that a depth tile set hiding everything reports zero
  visible quads and one that hides nothing reports all of them.
- Files: `block_visibility.rs`.

## Task 4: Hook into the session

- Acceptance: the resident unit is sampled against the initial probe's tiles,
  and each band is sampled against the probe taken before that band's draws.
  Nothing about staging, drawing, bands or budgets changes. The trace carries
  the unit name, the page count, the sampled and visible block and quad counts,
  and the diagnostic's microseconds.
- Verify: the existing GPU suite passes; a run with the diagnostic disabled
  produces the same image and the same drawn-quad totals.
- Files: `residency_depth.rs`, `residency_frame.rs`.

## Task 5: Camera sweep and results

- Acceptance: the profiling example can sweep 12 yaw values at three
  elevations when the diagnostic is enabled, and the raw per-camera,
  per-unit statistics are recorded in `docs/`.
- Verify: a run on `000001` produces statistics for every camera, and the
  diagnostic's cost per frame is stated.
- Files: `crates/cli/examples/residency_profile.rs`,
  `docs/block-visibility-results.md`, `tasks/todo.md`.

## Risks

- The diagnostic's CPU cost could shift the CPU/GPU balance inside a band.
  Mitigation: report the cost, and note that the ratios do not depend on it.
- Block cubes are conservative: a block whose quads occupy a sub-box hides less
  often than its quads would. Mitigation: state it; the ratio is a lower bound
  on what a tighter bound could remove.
- Sampling blocks uniformly over a page spends samples on empty blocks.
  Mitigation: the estimator weights by quad count, so it stays unbiased; the
  cost is variance, not bias.

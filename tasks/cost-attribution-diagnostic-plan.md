# Implementation Plan: Cost-Attribution Diagnostic

**Status:** Proposed
**Date:** 2026-12-04
**Spec:** `tasks/cost-attribution-diagnostic-spec.md` (revision 4)
**Companion plan:** `tasks/gpu-geometry-cost-calibration-plan.md`, fully
independent and parallelisable.

## Overview

Build a CPU-only diagnostic that loads a `.litematic`, builds a dense occluder
grid, runs a conservative ray-occlusion test, attributes every mesh quad to a
block, and prints ten report sections that kill or confirm twelve hypotheses
about where `000001`'s interactive cost lives. It changes no rendered image and
no default of `render`, `animate`, or `serve`.

## Architecture Decisions

- **New module `crates/render/src/visibility/`, six files.** A scene-level
  analysis beside `camera.rs`, not a rasterizer stage, so it compiles without
  the `gpu` feature and its tests run in the default gate. Six files keeps each
  under the 800-line rule.
- **A `diagnostics` cargo feature gates the whole module and its public entry
  points.** An example is a separate crate and cannot see `pub(crate)`, so the
  entry points must be `pub`; the feature keeps the crate's default public API
  unchanged. `blockscope-cli` forwards it.
- **The four production internals stay `pub(crate)`.** `compact::qualify`,
  `cull::page_cull`, `residency_encode::page_visible`, and
  `instance::face_visible` widen from `pub(super)` and no further. A diagnostic
  needs to observe production state; that does not make those internals a
  stable contract.
- **Tests that need an internal are unit tests inside `src/`.** `tests/*.rs` is
  a separate crate and cannot see `pub(crate)`; this is why the parity test
  lives in `visibility/parity.rs`.
- **One `Cell` array, 24 bytes, `size_of`-pinned.** The occluder flags live in
  `Cell::flags` rather than a second per-block grid, so the documented budget
  is the real footprint. `--max-cells` bounds this array only; the process
  allocation is measured and reported separately.
- **The mesh is built once and attributed once.** Per-block counter and
  face-group tables make every camera, spacing, predicate, and granularity
  combination a pure aggregation, which is what keeps a ten-section report
  affordable on a 9.39M-cell scene.
- **`f32` main path, `f64` reference, camera-relative depths, span-scaled
  `EPS`.** The differential test asserts wrong culls, not agreement.
- **The highest-risk task is third.** The coverage buffer's conservativeness is
  the foundation of every number; if the brute-force oracle fails, nothing above
  it is worth building.

## Dependency Graph

```text
T1 features, scaffold, Cell
    |
    +-- T2 occluder grid, predicate move
    |       |
    |       +-- T3 coverage buffer + brute-force oracle   <- highest risk
    |               |
    |               +-- T4 f64 reference, wrong-cull differential
    |               |
    |               +-- T9 pyramid
    |
    +-- T5 attribution tables
            |
            +-- T6 ladder + waterfall  --> T7 depth, per-page waste
            |        |
            |        +-- T10 memory accounting
            |        +-- T11 census, predicate sensitivity
            |
            +-- T8 record classes
                     |
                     +-- T12 parity  --> T13 example, docs
```

## Task List

### Phase 1: Foundation, fail fast

- [ ] **T1: `diagnostics` feature and `visibility/` scaffold.** Add the feature
  to both crates and gate the module in `lib.rs`. No types yet: an unused
  struct would warn under `-D warnings` or need a suppression, so `Cell` lands
  in T2 where the grid first constructs one.
  - Acceptance: the crate builds with no features, with `diagnostics`, and with
    `diagnostics,gpu`; no `pub` item exists outside the feature; the default
    public API of the crate is unchanged.
  - Verify: `cargo clippy --workspace --all-targets -- -D warnings`;
    `cargo clippy --workspace --all-targets --features
    blockscope-render/diagnostics -- -D warnings`;
    `cargo test -p blockscope-render`.
  - Dependencies: none.
  - Files: `crates/render/Cargo.toml`, `crates/cli/Cargo.toml`,
    `crates/render/src/lib.rs`, `crates/render/src/visibility/mod.rs`.
  - Scope: S.

- [ ] **T2: `Cell`, its layout pin, the occluder grid, and the predicate
  move.** Define `Cell { counts: u64, face_counts: [u16; 7], flags: u8 }` with
  `#[repr(C)]` and assert `size_of::<Cell>() == 24`. Fill `Cell::flags` from
  `ColorBlockCatalog` and `BlockModel::occludes`; move
  `opaque_full_cube_predicate` out of `cull.rs` into `visibility/grid.rs` as
  `pub(crate)` and have `cull.rs` import it.
  - Acceptance: `size_of::<Cell>() == 24` is asserted by a test; flags match
    `occludes()` for full cubes, cutout, translucent, and air; `cull.rs`
    behaviour is unchanged; every existing GPU test passes.
  - Verify: `cargo test -p blockscope-render --features diagnostics grid`;
    `cargo test -p blockscope-render --features gpu --test gpu`.
  - Dependencies: T1.
  - Files: `crates/render/src/visibility/attribution.rs`,
    `crates/render/src/visibility/grid.rs`,
    `crates/render/src/rasterizer/gpu/cull.rs`.
  - Scope: M.

- [x] **T3: coverage buffer and visibility test.** The lattice, the slab test,
  the sub-sample coverage buffer, `first_block`, the frustum predicate, and the
  oracle.
  - Acceptance, as corrected by the implementation: zero false culls at
    `CoverageOptions::VALIDATED` across three cameras and three seeds; every
    other resolution records false culls, oracle-visible count, and rate without
    a zero assertion; one coarse-resolution false cull is pinned as a known
    error; spacing sensitivity is recorded and no monotonicity is asserted,
    because the invariant does not hold for this design.
  - Verify: `cargo test -p blockscope-render --features diagnostics --lib`.
  - Dependencies: T2.
  - Files: `crates/render/src/visibility/coverage.rs`.
  - Scope: M.
  - Outcome: the gate fired once. The buffer extent was computed from one
    block's corners instead of the grid's AABB, which made the buffer 2x2 cells
    for a 6^3 scene and produced a lattice-independent false-cull count. Fixed;
    the error now shrinks with lattice density and is zero at the validated
    default. Two spec claims were corrected with it: the conservativeness
    argument, and the monotonicity invariant.

- [x] **T4: `f64` reference and wrong-cull differential.** Camera-relative
  depths, `EPS = max(1e-3, depth_span * 1e-6)`, and the `f64` path behind
  `DepthPrecision`.
  - Acceptance: no block that `f64` keeps is hidden by `f32`; overall agreement
    is reported, not asserted; the band population around `EPS` is reported.
  - Verify: `cargo test -p blockscope-render --features diagnostics --lib`.
  - Dependencies: T3.
  - Files: `crates/render/src/visibility/coverage.rs`.
  - Scope: S.
  - Outcome: zero wrong culls across 6^3 and 4x4x1200 scenes at two cameras.
    Agreement was 216/216 and 19200/19200. The band around the threshold held
    66, 63, and 48 blocks, so precision could have flipped them and did not.
    The long box reached a depth span past 1000 and took the scaled EPS branch
    at 0.001200, so the branch is exercised rather than assumed.

### Checkpoint: Foundation

- [x] Zero false culls against the oracle at `CoverageOptions::VALIDATED`,
      across three cameras and three seeds. The earlier criterion, "at every
      spacing and sub-sample count", was falsified by the implementation: coarse
      lattices genuinely make false culls.
- [x] Spacing sensitivity is recorded and no monotonicity is asserted, because
      the invariant does not exist for this design. The earlier criterion,
      "monotonicity holds", was falsified the same way.
- [x] One coarse-resolution false cull is pinned as a known error, so the
      limitation cannot disappear silently.
- [x] The `f32` path never hides a block the `f64` reference keeps, and the
      band around the threshold is reported.
- [x] No existing GPU test changed behaviour: 53 pass.
- [x] Three feature combinations compile, with no `pub` item outside
      `diagnostics`.
- [x] The T3 gate fired once and was resolved: the buffer extent came from one
      block's corners instead of the grid's AABB. The error now shrinks with
      lattice density and is zero at the validated default.

### Phase 2: Measurement core

- [x] **T5: attribution tables.** Stream the mesh with
  `build_mesh_streaming_with_options` and unlimited `MeshLimits`; attribute
  every quad to `floor(centroid - 0.5 * normal) + page.origin`; fill the
  six-counter table and the face-group table; abort on overflow.
  - Acceptance: the counter table sums to `MeshStatistics` per layer and the
    face-group table sums to the same total; a block over 1023 quads in one
    class and a block over 65535 in one face group both abort loudly, never
    saturate or truncate.
  - Verify: `cargo test -p blockscope-render --features diagnostics --lib`.
  - Dependencies: T1.
  - Files: `crates/render/src/visibility/attribution.rs`,
    `crates/render/src/visibility/grid.rs` (`cell_mut`), and
    `visibility/mod.rs` plus `lib.rs` for the re-export. Four files against the
    planned one: the extra three are the mutable accessor and the export that
    keeps the public entry point from being dead code.
  - Scope: M.
  - Outcome: per-layer sums equal `MeshStatistics` exactly and the face-group
    total equals `statistics.quads`, on a scene mixing full cubes, stairs,
    slabs, fences, glass, leaves, water, and a plant. A lone stone block keeps
    all six of its boundary faces. Both overflow guards panic. `QuadNormal` is
    not exported from `blockscope-mesh`, so the axis-normal test reads the
    reconstructed normal from `MeshPage::quad_normal`, which reconstructs axis
    normals exactly.

- [x] **T6: granularity ladder and drop-reason waterfall (sections 2, 3).**
  The five rungs with all nine columns, and the four-stage waterfall with
  cumulative and incremental CPU time, triangles saved, and the projected-area
  split. Include a minimal example so the slice is runnable end to end.
  - Acceptance: all five rungs print; the waterfall buckets sum to all quads;
    the CPU columns are present and no ratio column exists; the region rung
    uses the production `REGION_BLOCKS = [256, 64, 256]`.
  - Verify: `cargo run --release -p blockscope-cli --features diagnostics
    --example cost_attribution -- fixtures/private/000001.litematic`.
  - Dependencies: T3, T5.
  - Files: `crates/render/src/visibility/aggregate.rs`,
    `crates/render/src/visibility/attribution.rs` (face-group mirror, area
    buckets), `crates/render/src/visibility/grid.rs` (`index_of` visibility),
    `crates/render/src/visibility/mod.rs` and `lib.rs` (exports),
    `crates/cli/examples/cost_attribution.rs`.
  - Scope: M.
  - Outcome on `000001`, yaw 45 / elevation 30 / 1280x720 auto-fit: occlusion
    drops 80,145,290 of 87,884,623 quads, frustum drops none, backface drops
    3,719,925, and 4,019,408 quads are submitted, 4.57 percent. The ladder shows
    the trade-off the granularity question turns on: region submits 45.8M quads
    at 3.23 GB and does not fit the working set, page submits 10.8M, block
    submits 4.0M but needs 2,144,890 draw calls. Four conservation and
    consistency checks pass in the report.
  - Two defects the run exposed and this task fixed. First, 54,280 quads were
    attributed outside the grid: a quad on the scene's outer face has its
    centroid exactly on `max_exclusive`, and stepping back along the normal only
    pulls it inside when the normal points outward, so an inward normal landed
    outside. Attribution now clamps into the grid. Second, the ladder summed
    only the visible blocks of each kept unit instead of the whole unit, which
    made all five rungs report the same quad count and hid the trade-off
    entirely; a kept unit now submits every record it holds.
  - `require_complete_coverage` was replaced by `require_a_meshed_scene` plus
    `coverage_gap`. Refusing on unknown blocks would make the diagnostic
    unusable on its own target fixture, which has 1,445,946 of them; the gap is
    now stated prominently instead.

- [x] **T7: depth distribution and per-page waste (sections 4, 5).**
  - Acceptance, as corrected by the maintainer: the depth distribution reports
    three labelled sequences (attributed, visible, submitted) rather than one;
    per-page waste reports allocation capacity, actual occupancy, and
    unsubmitted geometry as three independent quantities and never as one waste
    rate; both read the same `Cell` table and re-derive no geometry.
  - Verify: `cargo run --release -p blockscope-cli --features diagnostics
    --example cost_attribution -- fixtures/private/000001.litematic`.
  - Dependencies: T6.
  - Files: `crates/render/src/visibility/depth.rs`,
    `crates/render/src/visibility/waste.rs`, `visibility/mod.rs`, `lib.rs`, and
    the example.
  - Scope: M, against the planned S: two new modules rather than an extension of
    `aggregate.rs`, which was already near the line limit.
  - Outcome on `000001`:
    - **H8 is answered in camera space, not world X.** A world-axis histogram
      was implemented first and does not answer the question: at yaw 45 /
      elevation 30 no world axis is the view direction. The camera-space
      distribution is the mean of each block's eight corners' `(p - c) · f`.
      Visible quads fall monotonically from 1,327,627 at depth -67.91 to 9,560
      at 67.91, and are zero in the last three bins beyond 90.55 of a
      -181..181 range. So the visible set is **front-loaded but not a thin
      shell**: it reaches about half the depth range, and the far third is
      entirely culled. Occlusion is a real lever on this scene. The world-axis
      table is retained beside it as a scene histogram, not as evidence.
    - Per page: sparse pages are not the problem. 881 drawn pages, 9 under one
      percent drawn, submitting 470 quads between them. The median drawn page
      has 41.7 percent of its blocks drawn and 38,074 unsubmitted quads, so
      page granularity submits 10.8M quads where 4.02M are needed and the 2.7x
      over-submission is entirely whole-page submission.
    - The percentile population is stated in the report: drawn-fraction and
      per-drawn-block percentiles are over pages with at least one drawn block
      (881 of 2744), not over every page. `p50 = 41.7%` is the median drawn
      page.
    - The arena's size-class rounding charges 5,378,065,196 bytes for
      3,227,049,836 bytes of records, a slack of 2,151,015,360 bytes, 66.6
      percent of occupancy. The ladder's byte column is therefore renamed
      `occupancy B`, and the report states that the slack is allocator cost on
      this page mix, not reclaimable memory or a GPU saving.
  - Unsubmitted geometry is counted in **quads, not bytes**: `Cell` carries face
    groups and record classes as orthogonal counters, so a quad's class cannot
    be recovered from its group and a byte figure would have to assume a split.
  - Exit codes are explicit and tested: 0 when the report is produced, 1 on a
    load, grid, attribution, camera, coverage, area, or empty-scene failure.
    The earlier `Exited with code 1` in the transcript was the shell reporting a
    truncated pipeline, not the program.

### Checkpoint: Measurement core

- [x] The two most valuable tables print on `000001`.
- [x] Attribution matches `MeshStatistics` exactly.
- [x] A first number exists for H2, H3, H5, H8, and H9.
- [x] Review with the maintainer before adding the remaining sections.

**Closed 2026-12-05.** Evidence: 100 lib tests, 2 example tests, 53 gpu
integration tests, clippy under five configurations, fmt. The attribution
deviation is measured at -0.164% on the submitted count and recorded in the
report. The depth distribution is camera-space, not world X. The percentile
populations are stated. Exit codes are 0 or 1 and tested.

**Boundary carried into T8.** The ladder's 2.69x is the ratio of submitted
quads between page and block granularity. It is a geometric count ratio, not a
memory amplification factor, and T8 must not reinterpret it. T8 answers record
classes, storage representation, and byte cost on their own terms.

### Phase 3: Remaining sections

- [x] **T8: record classes and bytes (section 6).** The `gpu`-less
  approximation, production `qualify` through `pub(crate)` when the feature is
  on, and the 32/92-byte split per layer.
  - Acceptance, as corrected: without `gpu` every byte row is labelled an upper
    bound on eligibility; with `gpu` classification is production `qualify`; the
    section reports record class, representation, and byte cost on their own
    terms and never reinterprets the ladder's submitted-quad ratios.
  - Verify: `cargo test -p blockscope-render --features diagnostics,gpu --lib`;
    both example configurations.
  - Dependencies: T5.
  - Files: `crates/render/src/visibility/records.rs`,
    `crates/render/src/visibility/attribution.rs`,
    `rasterizer.rs` and `gpu/mod.rs` (the `compact_qualifies` wrapper),
    `visibility/mod.rs`, `lib.rs`, and the example.
  - Scope: M.
  - Outcome on `000001`, colour catalogue, both classifiers run:
    - The approximation over-claims compact eligibility by 11 quads of
      87,884,623 (0.000013%): 80,972,258 compact against production's
      80,972,247, and 3,227,049,836 scene bytes against 3,227,050,496. The
      direction is as documented, so the approximation understates bytes by 660.
    - Arena fallback quads (opaque plus cutout) are 1,248,382 and translucent
      fallback quads are 5,663,994. **The planned "without `--jar` the section
      prints not applicable" clause is falsified:** the colour catalogue does
      produce fallback quads, in both the arena layers and the translucent one.
      The section reports the split instead.
    - Submitted quads are exact at 4,019,408. Submitted bytes are a bracket,
      [128,621,056, 369,785,536], not a figure: `Cell` carries face groups and
      record classes as orthogonal counters, so a submitted quad's class cannot
      be recovered and an exact number would have to assume a split.
  - Two cross-section checks were added and pass: record scene bytes equal the
    per-page occupancy total, and the class split partitions the quad total.
  - `compact::qualify` stays `pub(super)`; a `compact_qualifies` wrapper in
    `gpu/mod.rs` returns a bool so the private `CompactQuad` never widens. The
    wrapper is gated on `all(gpu, diagnostics)` because the diagnostic is its
    only consumer.

- [x] **T9: pyramid (section 7).** Three visual rules (`majority`,
  `opaque-majority`, `material-class`), the conservative
  `all-children-opaque` occluder rule, a real coarse `Scene` meshed by the
  production mesher, and the coarse occluder fraction per level.
  - Acceptance, as corrected by the maintainer: the three visual rules are
    independent strategies with stated tie-break and air handling; the occluder
    rule is strictly all-children-opaque and treats a missing, out-of-bounds, or
    unclassifiable child as non-opaque; every level goes through the production
    mesher on a real coarse `Scene`; the projected-pixel figure states its
    projection and aggregation; the source scene is untouched; the result is
    reproducible on a fixed fixture and camera.
  - Verify: `cargo test -p blockscope-render --features diagnostics pyramid`;
    `cargo run --release -p blockscope-cli --features diagnostics --example
    cost_attribution -- fixtures/private/000001.litematic`.
  - Dependencies: T3, T5.
  - Files: `crates/render/src/visibility/pyramid.rs`, `occluder.rs` (a `fluid`
    and a `known` field on `BlockClass`, and `Clone`), `grid.rs` (`FLAG_UNKNOWN`),
    `visibility/mod.rs`, `lib.rs`, and the example.
  - Scope: M.
  - Outcome on `000001`, yaw 45 / elevation 30, levels 1 to 3:
    - **Coarse occluders are zero at every level under every rule.** The
      numerator is cells whose every child exists, is known, and is an opaque
      full cube. With 23,815 states mixed at random, and 15.4 percent of blocks
      unknown to the colour catalogue, no 2^3 let alone 8^3 window closes. This
      confirms the plan's prediction and falsifies any hope that coarse
      occlusion helps a material catalogue.
    - **The mesh does collapse, by 8x per level**: 87,884,623 source quads fall
      to 11,675,103 (level 1, majority), 1,439,199 (level 2), and 153,925
      (level 3), which is 7.5x, 61x, and 571x against the source. The ratio is
      8x per level rather than 64x because the coarse scene has 1/8 the blocks
      and quads scale with blocks: about 9.8 quads per coarse block against 9.36
      per source block.
    - **The three rules differ only in the near field.** Level 1 quads are
      11,675,103 / 11,077,792 / 11,419,273 for majority / opaque-majority /
      material-class, a spread of 5.4 percent. Levels 2 and 3 differ by under
      9 percent. So on this fixture the rule choice is a second-order question,
      and no rule is declared the winner.
    - **Mixed cells are 99.06 percent at level 1 and 100 percent at levels 2
      and 3.** No coarse cell is uniform at 4 or 8 blocks, which is why the
      occluder numerator is zero.
    - Projected pixels are identical for mean and max at every level (38.2,
      152.9, 611.7) because the scene is a uniform cube and every cell projects
      to the same AABB. That is a sanity signal, not a measurement of coverage;
      the figure is an AABB estimate and the report says so.
  - Cost: building three rules over three levels takes the report run from
    seconds to about two minutes on `000001`, because each level visits every
    block. A per-address classification cache keeps it from being much worse.

- [x] **T10: memory accounting and staged timings (section 8).** Logical size
  from `capacity() * size_of::<T>()` per structure, measured process peak, the
  ratio between them, and the checkpoints.
  - Acceptance, as corrected by the maintainer: logical capacity uses
    `capacity()`, not `len()`; the three currencies are never added together;
    the peak is labelled a high-water mark for the whole process and is never
    read as a stage allocation; process current and peak are separate columns;
    the parsed scene and textures are named as process memory the diagnostic
    does not own; the cap is called a **cell allocation budget** and bounds the
    `Cell` array only; a platform that cannot answer prints `unavailable`
    rather than being filled from another currency; the cap is enforced before
    allocation.
  - Verify: `cargo test -p blockscope-render --features diagnostics memory`;
    `cargo test -p blockscope-render --features diagnostics grid`.
  - Dependencies: T1, T6.
  - Files: `crates/render/src/visibility/memory.rs`, `grid.rs`
    (`new_with_limit`, `capacity`, `logical_bytes`), `coverage.rs` and
    `aggregate.rs` (logical bytes), `crates/render/Cargo.toml` (the two Windows
    features `GetProcessMemoryInfo` needs), `visibility/mod.rs`, `lib.rs`, and
    the example.
  - Scope: M.
  - Outcome on `000001`, Windows, `GetProcessMemoryInfo`:
    - Checkpoints: after parse 61.8 MB current / 97.3 MB peak; after grid
      287.8 / 339.5; after attribution 290.9 / 456.3; after visibility 426.1 /
      574.8; after the three pyramids 442.1 / 686.5 MB. The `Cell` array is
      225,454,344 B of its 402,653,184 B budget, which is the whole of the first
      diagnostic column and is exactly the 9,393,931 cells the fixture needs.
    - Diagnostic-owned logical capacity at the end is 230,974,092 B, so the
      process peak is 2.97x the diagnostic's own arrays. The remaining memory is
      the parsed scene, the material snapshot, the mesher's transients and the
      allocator, which the report names as not owned.
    - **The accounting found a real defect in T6's code.** The first run peaked
      at 3.07 GB, 13.29x the diagnostic's arrays, and bisecting by checkpoint
      placed it in `ladder()`: the block rung built a
      `HashMap<[i64; 3], Unit>` with one entry per block, about 9.4M entries and
      well over a gigabyte of transient memory, for a quantity a single pass
      over the cells computes directly. The block rung now folds each visible
      cell without a map, both paths share one `fold_unit`, and the existing
      "block rung equals the waterfall" test still passes. Peak fell from
      3.07 GB to 686.5 MB and the ratio from 13.29x to 2.97x.
  - Not measured, and said so in the report: the streaming mesh chunk is
    transient and not retained, and `Vec<bool>` capacity is reported as bits.
  - The `--max-cells` cap is a `Cell` array budget: `2^24 * 24 = 384 MiB`, and a
    scene above it is refused before the allocation with the count and the cap
    in the message.

- [x] **T11: census and predicate sensitivity (sections 1, 9).** The
  `wallPages` census computed from the diagnostic's own grid, and the waterfall
  repeated for the three occluder sets.
  - Acceptance, as corrected by the maintainer: the census states its definition,
    its denominator and its page granularity, and **compares against the
    production `PageGraph::wall_summary` rather than declaring agreement from
    equal-looking numbers**; the three predicates are counterfactual
    sensitivity probes, labelled as such, with translucent explicitly not
    presented as a reliable occluder; everything but the occluder set is held
    fixed; each row reports the occluder block count and share, the visible
    block count, the occlusion drop and the submitted quads, not just a final
    rate; the waterfall's conservation still holds under each predicate.
  - Verify: `cargo test -p blockscope-render --features diagnostics census`;
    `cargo run --release -p blockscope-cli --features diagnostics,gpu --example
    cost_attribution -- fixtures/private/000001.litematic`.
  - Dependencies: T2, T6.
  - Files: `crates/render/src/visibility/census.rs`, `coverage.rs`
    (`OccluderSet`, `new_with_occluders`), `rasterizer/gpu/cull.rs` and
    `rasterizer.rs` (the read-only `production_wall_summary` accessor),
    `visibility/mod.rs`, `lib.rs`, and the example.
  - Scope: M.
  - Outcome on `000001`, yaw 45 / elevation 30:
    - **Census: 0 of 2,744 pages, and the production `PageGraph` says the same
      thing from a different implementation.** The report prints both numbers
      and marks them as agreeing or diverging, so the agreement is evidence
      rather than an assumption. Only 2,064,366 of 9,392,707 non-air blocks are
      opaque full cubes, 21.98 percent, which is why no 16 x 16 face closes.
    - **Sensitivity, everything else fixed:**

      | occluder set | occluder blocks | share | visible blocks | occlusion drop | submitted | delta |
      | --- | ---: | ---: | ---: | ---: | ---: | ---: |
      | opaque (production) | 2,064,366 | 21.98% | 856,899 | 80,145,290 | 4,019,408 | 0 |
      | opaque+cutout | 3,053,548 | 32.51% | 621,253 | 82,348,740 | 2,869,430 | -1,149,978 |
      | opaque+cutout+translucent | 3,070,510 | 32.69% | 618,373 | 82,375,844 | 2,855,349 | -1,164,059 |

    - **The cutout relaxation carries almost all of the headroom.** Adding
      cutout removes 1,149,978 submitted quads, 28.6 percent of the production
      figure; adding translucent on top removes only 12,881 more, about one
      percent of that gain. The theoretical ceiling from relaxing the predicate
      is therefore about 29 percent of the submitted set, and it is reached by
      cutout rather than by translucency. Both relaxations are marked
      counterfactual: a cutout block has alpha holes and a translucent block is
      see-through, so neither is a valid production occluder and neither is
      offered as an optimisation.
    - **The production row reproduces the ladder's block rung exactly**
      (856,899 visible blocks and 4,019,408 submitted quads), which is the
      check that both sections use the same scene, camera and attribution.
    - Conservation holds under all three predicates: dropped plus submitted
      equals the quad total, which equals `MeshStatistics.quads`.
  - The census uses one map entry per page, not per block, so it does not
    reintroduce the defect the memory section found.

### Checkpoint: All sections

- [ ] All ten sections print for the three default cameras.
- [ ] The memory report separates logical size from process allocation and
      never sums them.
- [ ] No section claims a frame rate.

### Phase 4: Parity and delivery

- [x] **T12: production parity (section 10).** Read-only `pub(crate)` accessors
  for production's classifiers, `visibility/parity.rs`, and a synthetic branch
  probe over full cubes, stairs, slabs, fences, glass, leaves, water and a plant.
  - Acceptance, as corrected by the maintainer: TP, FP, TN, FN, the raw decision
    difference, the per-layer split and the one-directional rule print for every
    classifier; no bare accuracy is reported; the synthetic probes check that
    each block reaches its classification path, not merely that it appears in a
    fixture; the record-class comparison reuses production `compact::qualify`
    rather than a re-stated statistic.
  - Verify: `cargo test -p blockscope-render --features diagnostics,gpu --lib
    parity`; `cargo run --release -p blockscope-cli --features diagnostics,gpu
    --example cost_attribution -- fixtures/private/000001.litematic`.
  - Dependencies: T8, T11.
  - Files: `crates/render/src/visibility/parity.rs`,
    `rasterizer/gpu/mod.rs` and `rasterizer.rs` (three read-only accessors),
    `visibility/mod.rs`, `lib.rs`, and the example.
  - Scope: M.
  - Outcome on `000001`:
    - **Record class: FP 11, FN 0, 87,884,623 decisions, the rule holds.** All 11
      are translucent; opaque and cutout are exact. This is the same 11 that
      task 8 measured, reproduced decision by decision against production
      `qualify` rather than from a summary.
    - **Face group: 42 decisions, 0 differences.** The diagnostic's mirror and
      `instance::face_visible` agree on every group and direction probed.
    - **Visibility: FP 1,198 of 2,744 pages, the page-level rule is violated.**
      See the open question below.
    - **Branch probes: 8 of 8 pass**, and the layer column shows the point the
      probe exists for: stairs, slabs and fences render in the opaque layer but
      are not opaque full cubes, so none of them may occlude.
  - **Status: PASS WITH DOCUMENTED DEVIATION, not a full pass.** Two deviations
    from the original acceptance criteria are recorded rather than absorbed:
    1. *Visibility.* The criterion "visibility false positives must be zero" is
       **not met** and is **not achievable across these granularities**. The row
       is reported as `NOT COMPARABLE - GRANULARITY MISMATCH` and is not used as
       a parity gate. FP 1,198 of 2,744 is kept as a measured number. The report
       states: production page visibility and diagnostic block visibility
       operate at different granularities, their decisions are not expected to
       form a subset relationship, and the confusion matrix describes observed
       disagreement rather than classifier correctness. The result is **not**
       evidence that the diagnostic is more accurate than production's graph.
    2. *Record class.* The criterion "with `gpu` on, record-class false
       positives are zero" is split into two different questions, because read
       literally it would make the row a comparison of production with itself.
       The independent approximation audit reports **11 false positives** and is
       kept. The report path is separately verified, at run time, to delegate to
       production: the compact-quad count the byte section used equals
       production's compact count (80,972,247 both), which is checked in the
       report rather than inferred from the code. That check is **count-level,
       not a per-quad identity proof**: two different quad sets of equal size
       would pass it. It establishes which implementation ran, not that the
       result is identical. A stronger check would compare compact eligibility
       per quad or a stable per-layer summary digest, and is a follow-up rather
       than a rework. An independent parity proof for the reporting path is
       **not applicable**, because it is the same implementation.

### Constraint for the structured-report migration

`Sections` is the **single owner** of every computed result. Execution fills it
once; Markdown and JSON both read that one instance.

- Computation happens once per run.
- No formatter recomputes a statistic.
- `print_*` may not touch the mesh, the grid, or a production classifier to
  derive a reported number.
- `--section` affects presentation and execution scope only, never the numbers a
  section would produce.

**Known violation to fix during the migration.** `print_sensitivity` builds three
`Coverage` instances, runs `visibility` three times and calls `waterfall` three
times *inside the printer*. That is a second computation path by construction:
the numbers exist only as a side effect of printing. They must move into
execution as a `sensitivity: Outcome<Vec<SensitivityRow>>` value, so JSON can
report the same three rows without recomputing them and a `--json` run does not
silently skip the work that produces them.

`print_checks` reads several locals (`fall`, `rows`, `statistics`, `records`,
`waste`, `memory`); once those are `Sections` fields it must read them from
there, and any figure it derives must be derived from `Sections` fields rather
than re-querying `Grid`.

**Review criterion for `print_checks`, fixed before the migration.** After the
migration its parameter list must contain **only the structured results it
displays**: no `Grid`, no `Scene`, no `Camera`, no mesh or attribution input.
Deriving a ratio from two `Sections` fields is fine; holding a handle that could
recompute one is not. A function whose numbers happen to come from `Sections`
today but which still receives a `Grid` has not been migrated, because it retains
the ability to compute its own.

**The signature alone is not the test.** A type without a `Grid` field can still
hold one behind a reference or a wrapper, so the review is: does anything
reachable from the parameter list own or borrow a `Grid`, `Scene`, `Camera`,
mesh, or attribution input? Checking that the argument list no longer names
`Grid` is necessary but not sufficient.

**Verification method, fixed after a mistake.** Run the test with its output
redirected to a file, capture `$LASTEXITCODE` immediately, and only then filter
the file for display. A pipeline such as `cargo test ... | Select-String` reports
the last command's status, not cargo's, so `test result: ok` inside filtered
output is evidence of what ran and **not** evidence that the command succeeded.
A run is recorded as passing only when cargo's own exit code is 0.

Re-verified this way: example tests 0, one-block baseline 0, `000001` baseline 0
(445 s).

**Migration order, fixed:**
1. sensitivity into `Sections`; **done** (`8af5805`)
2. verify Markdown and JSON read the same rows; **done** (`8af5805`)
3. waterfall and ladder into `Sections`; **done** (`3a16a90`)
4. `print_checks` reads `Sections` and loses every `Grid` access; **done**
   (`3a16a90`)
5. remaining sections;
6. both baselines re-run in full; **done for steps 1-4**.

**State after step 4 (`3a16a90`).** `Sections` owns `waterfall`, `ladder`,
`sensitivity` and `checks`. `print_waterfall` takes `&WaterfallSection`, whose
`total` and `submitted` execution already resolved; `print_ladder` takes the rows
of the same instance; `print_checks` takes `&Checks`, the verdicts `run_checks`
decided in execution. Nothing reachable from those parameters owns or borrows a
grid, a scene, a camera, a mesh or an attribution input, and the old
`print_checks` signature no longer compiles.

Waterfall and ladder are computed even when `--section` excludes them: the checks
section and the sensitivity cross-check read them, so skipping the computation
would change what another section reports.

Because those two sections are computed but may be out of scope, the JSON
formatter applies the scope itself (`scoped()`): a section `--section` excludes
is reported as `skipped` with no value, exactly as the census is. Without that,
adding waterfall and ladder to the JSON report would have leaked their numbers
into a filtered run (`73f59e2`).

Verified with cargo's own exit codes against the final commit: example tests 0
(17 passed), one-block baseline 0, `000001` baseline 0, clippy 0 with
`diagnostics` and with `diagnostics,gpu`, and `cargo fmt --all --check` 0 with a
clean working tree afterwards.

### Step 5: per-section audit, then one section at a time

**Audit of every remaining section** (computation entry, what the printer holds,
who else reads the result). The dependency column decides execution scope: a
section another section reads must stay computed, a section nothing reads may be
skipped when `--section` excludes it. Output scope is applied separately, so a
section can be computed and still reported as `skipped`.

| section | printer holds today | read by | execution scope |
| --- | --- | --- | --- |
| census | `Grid`, `Scene`, `MeshStatistics`; derived the production verdict | nothing | scope-gated, **migrated** (`f6aa6fe`) |
| parity | `Grid`, `Scene`, `Camera`, `RenderOptions`, `threads`; **runs** `record_class_parity`, `face_group_parity`, `visibility_parity`, `branch_probes` and builds a zoom camera inside the printer | nothing | scope-gated, **not migrated: the next slice** |
| records | `RecordReport` (owned result) | checks | must stay computed |
| waste | `PageWaste` (owned result) | checks | must stay computed |
| memory | `MemoryReport` (owned result) | checks | must stay computed |
| depth + world | two `DepthDistribution` (owned results) | nothing | may be scope-gated |
| pyramid | `Pyramid` (owned results; holds `MeshStatistics`, no scene or camera) | nothing | may be scope-gated |
| rules, attribution | nothing; static text | nothing | not applicable |

So the two printers that still hold computation ability are **parity** and
**census**; census is done, parity is next. The rest already format owned
results, so their migration is ownership plus a JSON serializer plus the scope
rule.

**State after the census slice (`f6aa6fe`).** `Sections` owns `census`,
`waterfall`, `ladder`, `sensitivity` and `checks`. `print_census` takes only
`&CensusSection`, which carries every figure the section prints and the
production agreement verdict `run_census` decided; the JSON census previously
exposed six of the numbers the Markdown printed and now reads the same value.
Because nothing reads the census, an excluded run skips the computation and
reports the skip, and the section-filter note says which sections are skipped
instead of claiming none are.

Verified with cargo's own exit codes: example tests 0 (19 passed), one-block
baseline 0, `000001` baseline 0 (451 s), clippy 0 with `diagnostics,gpu`, and a
real run on `sign_test` whose census section is byte-identical to the previous
build's.

**Definitional edge found by the census test, recorded and not fixed here.**
`wall_census` opens a page face only for a non-opaque cell the grid holds, so a
page the scene covers only partly can be counted closed even though "all 256
blocks on that face" do not exist: the one-block scene reports 1 wall page of 1.
On `000001` the edge does not arise (0 of 2,744 walls), and under the `gpu`
feature production's own `PageGraph::wall_summary` reports the same 1 of 1 on
that scene, so the treatment is shared rather than a divergence. Whether a
partially covered page of opaque blocks should count as a wall page at all is an
open question for the census definition, not for this migration.

### Parity: audit, then whole-section migration

**Audit before the migration.**

- *Computation entries, all inside the printer*: `record_class_parity(scene,
  options, threads)`, `face_group_parity()`, `visibility_parity(grid, scene,
  camera, bounds, width, height)`, `branch_probes(threads)`, plus a zoom
  `Camera::new` built from `camera_zoom: Some(4.0)`. The report `camera`
  parameter was dead (`let _ = camera;`).
- *Result types*: `ClassifierParity` and `BranchProbe` hold only `&'static str`,
  `u64`, `bool`, `Option<[(u64, u64, u64, u64); 3]>` and `ParityStatus`, so
  nothing reachable from a structured parity value owns or borrows a grid, a
  scene or a camera.
- *Production boundary*: `ClassifierParity`, `ParityStatus`,
  `face_group_parity`, `record_class_parity` and `visibility_parity` are already
  exported under `all(gpu, diagnostics)`; `production_face_visible`,
  `compact_qualifies` and `production_page_cull` stay internal. The migration
  reuses the existing exports and adds **no** public item.
- *Dependency*: parity reads `records` for the reporting-path cross-check and is
  read by nothing, so it is scope-gated: an excluded run skips the computation.

**State after the parity slice (`9f18c4a`).** `Sections` owns `census`,
`waterfall`, `ladder`, `sensitivity`, `parity` and `checks`. `run_parity` does
every comparison and builds the zoom camera; `print_parity` takes only
`&ParitySection`, so it cannot run a comparison or re-derive the cross-check.

**Classification preserved.** `Holds` / `Violated` / `NotComparable` are carried
through unchanged. The visibility row stays `not-comparable` with its reason and
`isGate: false`; it is never flattened into a pass, a failure, or a
not-applicable section.

**Four states, each with its own producer.**

| state | when |
| --- | --- |
| measured | gpu build, section in scope |
| skipped | `--section` excludes parity (nothing else reads it) |
| not-applicable | no gpu feature, so there is no production classifier to compare against |
| not-run | the five sections with no structured execution path yet: records, pyramid, depth, waste, memory |

The last state is now explicit in the JSON instead of only a name list, so a
consumer cannot read absence as a zero. The parity section also records the
independent reporting-path proof as not applicable when the report itself
classified with production `compact::qualify`, which is the fact the prose
already stated.

Verified with cargo's own exit codes: example tests 0 (21 without gpu, 22 with),
one-block baseline 0, `000001` baseline 0 (446 s), clippy 0 on both feature
sets, and a real gpu run on `sign_test` whose parity section is byte-identical
to the previous build's.

**Two verification rules for step 1, both required:**
- *Field-by-field consistency*, not "JSON has three numbers": compare predicate
  label, occluder blocks, visible blocks, occlusion dropped and submitted quads
  between the two formatters.
- *Execution count*, not only final values: a counter on the per-predicate
  computation must show exactly three executions for one run. Comparing outputs
  alone cannot detect two formatters each computing the same numbers
  independently.

**The failure mode to avoid:** copying the computation from `print_sensitivity`
into execution and leaving the original in place. That is a third path, not a
migration. The replacement is wholesale: the printer's signature becomes
`&[SensitivityRow]`, so the compiler refuses the old shape.

- [ ] **T13: example completion, docs, and task list.** All three default
  cameras, three spacings, `--predicates`, `--jar`, `--max-cells`,
  `--section`, `--depth-precision`, JSON output, and the feature gating.
  - **Architecture, fixed before implementation** so the three concerns do not
    grow into each other:
    1. **Configuration** parses arguments, validates combinations, and sets
       defaults. No computation lives here.
    2. **Execution** runs the configured cameras, spacings, predicates and
       material source, and produces a **structured report value**.
    3. **Reporting** takes that value and renders it. Markdown and JSON are two
       formatters over the same value; **JSON is never parsed out of the
       Markdown**.
  - `--section` may only restrict which sections are executed and printed. It
    must not change the computation or the meaning of any other section, so two
    runs that both include a section produce the same numbers for it.
  - The material source (`colour` or `--jar`) is part of configuration and is
    reported as provenance, since the jar changes the mesh and the record-class
    split while the occluder predicate stays colour-based.
  - Acceptance: the example compiles under `diagnostics` and under
    `diagnostics,gpu`, printing "skipped" for parity without `gpu`; the rows
    land in `docs/performance-interactive.md` with the command that produced
    each; `--section` is verified not to change a section's numbers.
  - Verify: `just check`; `just check-gpu`; both example configurations.
  - Dependencies: T6 to T12.
  - Files: `crates/cli/examples/cost_attribution.rs`,
    `docs/performance-interactive.md`, `tasks/todo.md`.
  - Scope: M.

### Checkpoint: Complete

- [ ] Full gate green: `cargo fmt --all --check`,
      `cargo clippy --workspace --all-targets -- -D warnings`,
      `cargo test --workspace`, and the `gpu` equivalents.
- [ ] Tests 3, 14, 15, 16, and 17 pass; test 8 pins the cell layout.
- [ ] Every one of the twelve hypotheses has a printed number.
- [ ] The decision rules in the spec can be evaluated from the report.
- [ ] Ready for review.

## Parallelisation

- **Safe in parallel:** T4 with T5; T8, T9, T10, and T11 with each other once
  T3 and T5 are done; the entire companion plan (`G1` to `G5`) with any of
  this.
- **Must be sequential:** T1 to T2 to T3 is the foundation chain; T12 needs T8
  and T11; T13 needs everything.
- **Needs coordination:** T2 and T12 both touch `cull.rs`. T2 moves the
  predicate out; T12 widens `page_cull` to `pub(crate)`. Land T2 first.

## Risks and Mitigations

| Risk | Impact | Mitigation |
| --- | --- | --- |
| The conservativeness assertion fails at some spacing | The diagnostic's core claim is unsound | T3 is the Phase 1 gate; on failure, raise sub-sample density or switch to a masked-coverage variant before building any section |
| Quad-to-block attribution mis-assigns faces on block boundaries | Every count in the report is wrong | `centroid - 0.5 * normal`; the attribution invariant pins the total to `MeshStatistics` |
| `000001`'s mesh is about 6.5 GiB if built whole | Out of memory | Streaming sink from T5; memory checkpoints from T10; `--max-cells` refuses oversized scenes before allocating |
| A `pub(crate)` widening changes behaviour or breaks a GPU test | Regression in a shipped path | Visibility-only change, no logic; existing GPU parity tests are the gate in T2 and T12 |
| `size_of::<Cell>()` drifts when a field is added | The documented budget becomes wrong | Test 8 pins 24 bytes |
| Feature gating breaks the no-feature build | CI failure | Test 17 checks all three combinations |
| A predicted-milliseconds column is read as a measurement | A wrong decision | The spec forbids frame-rate claims; the column carries its non-linearity caveat; the companion plan replaces it with measurements |
| The `material-class` rule's class set is wrong | The pyramid conclusion is wrong | Three visual rules bracket the behaviour; the open question has a default |

## Open Questions

1. **Blocking T1.** Is the `diagnostics` cargo feature the right amount of
   surface, or should the diagnostic take the env-gated unit-test route that
   `cull.rs` already uses (`BLOCKSCOPE_CULL_SCENE` plus `--nocapture`) and add
   no public items at all? The feature keeps JSON output and flag parsing; the
   unit-test route leaves the crate's API completely unchanged.
2. **Has a default; blocks T9 only if changed.** Should `material-class` use
   the renderer's existing layer split as its classes, or a finer set that
   separates fluids from partial models?

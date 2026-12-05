# Spec: Cost-Attribution Diagnostic

**Status:** draft for review, revision 4. Diagnostic only: no renderer
behaviour changes, no image changes, no new CLI subcommand.
**Date:** 2026-12-04
**Supersedes:** `tasks/ray-occlusion-diagnostic-spec.md`, then revisions 1
to 3 of this file.
**Revision 3 changes:** the face-group table becomes `[u16; 7]` because the
`u8` bound is not provable, and the cell budget is recomputed from
`size_of::<Cell>()`, not from field sizes; the parity section reports
TP/FP/TN/FN with Positive defined per classifier; culling granularity and
drawing granularity are separated into a first-class subsection; the
pipeline-set observation becomes a statistic with an explicit non-goal; the
parity comparison reads production classifiers through `pub(crate)`, so no
internal detail becomes public API; the four open questions are resolved.
**Revision 4 changes:** crate visibility is specified end to end, because an
example cannot call a `pub(crate)` entry point at all and the previous
revision left that unresolved; the diagnostic entry points move behind a
`diagnostics` cargo feature so the default public API is unchanged; the cell
budget is stated to bound the `Cell` array only, and the report separates
logical structure size from measured process allocation.

**Context:** `000001` is refused as a full-geometry interactive session, and the
docs attribute that to memory, to vertex throughput, to sub-pixel geometry, to
the page-graph occluder predicate, to the 92-byte fallback record, and to
translucency, in six different places. This diagnostic produces the numbers
that separate those explanations.

## Objective

Answer one question with measurements: **where is `000001`'s interactive cost
actually located?**

Every candidate explanation is a hypothesis with the measurement that would
kill it. The diagnostic prints all of them in one run, from one scene load, so
a hypothesis is retired by a number rather than by an argument. It counts
geometry; it does not time the GPU, and it never claims a frame rate. GPU
timing is a separate deliverable: `tasks/gpu-geometry-cost-calibration-spec.md`.

## Hypotheses Under Test

| id | Hypothesis | Killed or confirmed by | Section |
| --- | --- | --- | --- |
| H1 | The scene does not fit the working set | resident bytes per granularity against the 2,358 MB working set | 2, 6 |
| H2 | Too many submitted vertices | submitted triangles per granularity against the 5M-triangle 60 fps budget | 2, 3 |
| H3 | The draw unit is too coarse for culling to work | the granularity ladder, with draw calls and state changes beside triangles | 2 |
| H4 | The occluder predicate is too weak | predicate sensitivity: opaque against opaque+cutout against opaque+cutout+translucent | 9 |
| H5 | Geometry is sub-pixel, so vertex work is wasted | projected-area histogram of the submitted quads | 3 |
| H6 | The 92-byte fallback record dominates memory | compact-eligible against fallback split, in bytes | 6 |
| H7 | Translucency is the cost | translucent share of the submitted set, and its occlusion result | 3, 6 |
| H8 | Visibility is deep, so occlusion cannot work at all | depth histogram of the visible blocks | 4 |
| H9 | A finer residency unit would pay | visible-block fraction per page, and quads submitted per visible block | 5 |
| H10 | The mip branch works | the pyramid ladder, three visual rules, one conservative occluder rule | 7 |
| H11 | The problem is CPU-side, not GPU-side | staged timings and milliseconds per page | 8 |
| H12 | The diagnostic's own model matches production | TP, FP, TN, FN, and the decision difference, per classifier and per layer | 10 |

## Tech Stack

Rust workspace, no new dependencies. CPU only; no `gpu` feature is needed for
sections 1 to 9. Two cargo features on `blockscope-render` are involved:

- **`diagnostics`** (new): compiles `visibility/` and its public entry points.
  Without it the default public API of the crate is byte-identical to today.
- **`gpu`** (existing): compiles the production classifiers that section 10
  compares against.

`blockscope-cli` gains a `diagnostics` feature forwarding to
`blockscope-render/diagnostics`. Sections 1 to 9 need `diagnostics`; section 10
needs `diagnostics,gpu`. `--jar` is optional and changes only the mesh, never
the occluder predicate.

## Commands

```bash
# Unit tests for the new module
cargo test -p blockscope-render --features diagnostics visibility
cargo test -p blockscope-render --features diagnostics,gpu visibility

# Full gate; the diagnostic needs no gpu feature
cargo test --workspace
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings

# The gpu gate, which the pub(crate) widening touches
cargo clippy --workspace --all-targets \
  --features blockscope-render/gpu,blockscope-cli/gpu -- -D warnings
cargo test -p blockscope-render --features gpu --test gpu

# The full report: three cameras, three lattice spacings, production predicate
cargo run --release -p blockscope-cli --features diagnostics \
  --example cost_attribution -- \
  fixtures/private/000001.litematic --width 1280 --height 720 --json

# One camera, one spacing, every predicate variant
cargo run --release -p blockscope-cli --features diagnostics \
  --example cost_attribution -- fixtures/private/000001.litematic \
  --camera 45,30,4,24,24,24 --sample-spacing 0.5 --predicates all

# Textured mesh, which is the only way section 6 is not "not applicable"
cargo run --release -p blockscope-cli --features diagnostics \
  --example cost_attribution -- fixtures/private/000001.litematic \
  --jar fixtures/private/texture/26.2-Fabric.jar

# The parity section, which needs both features
cargo run --release -p blockscope-cli --features diagnostics,gpu \
  --example cost_attribution -- fixtures/private/000001.litematic --section 10

# A scene above the default cell cap
cargo run --release -p blockscope-cli --features diagnostics \
  --example cost_attribution -- \
  fixtures/private/000002.litematic --max-cells 67108864
```

## Project Structure

```text
crates/render/Cargo.toml                     new `diagnostics` feature
crates/cli/Cargo.toml                        new `diagnostics` feature,
                                             forwards to the render crate
crates/render/src/visibility/mod.rs          new: public entry points
crates/render/src/visibility/grid.rs         new: occluder grid
crates/render/src/visibility/coverage.rs     new: coverage buffer, visibility test
crates/render/src/visibility/attribution.rs  new: per-block counter tables
crates/render/src/visibility/pyramid.rs      new: visual rules, occluder rule
crates/render/src/visibility/parity.rs       new: comparison against production
                                             classifiers, gpu-gated
crates/render/src/visibility/memory.rs       new: logical size and process peak
crates/render/src/lib.rs                     #[cfg(feature = "diagnostics")]
                                             pub use of the entry points only
crates/render/src/rasterizer/gpu/cull.rs     opaque_full_cube_predicate moves to
                                             visibility/grid.rs as pub(crate)
crates/render/src/rasterizer/gpu/{compact,instance,residency_encode,cull}.rs
                                             four items widen pub(super) to
                                             pub(crate); no behaviour change
crates/cli/examples/cost_attribution.rs      new: census, report, JSON
docs/performance-interactive.md              new subsection with the measured rows
tasks/todo.md                                task list
```

`visibility/` sits beside `camera.rs` rather than under `rasterizer/`: it is a
scene-level analysis, not a rasterizer stage, and it must compile without the
`gpu` feature so its tests run in the default gate. Six files rather than one
so each stays well under the 800-line rule.

### Crate visibility and how the diagnostic is invoked

This is a compile error if it is wrong, so it is specified rather than left to
the implementer. Three kinds of compilation unit are involved, and they do not
see the same items:

| Unit | Sees `pub(crate)` of `blockscope-render`? | Why |
| --- | --- | --- |
| `crates/render/src/**` unit tests (`#[cfg(test)] mod tests`) | **yes** | compiled as part of the library crate |
| `crates/render/tests/*.rs` | no | Cargo builds each integration test as its own crate, linking the library as an external dependency |
| `crates/cli/examples/*.rs` | no | an example is a separate crate for the same reason |

`crates/render/tests/gpu.rs` is the proof in this repository: it imports only
`blockscope_render::{...}`, and `backend::shared_context()` is `pub(super)`, so
an integration test could not obtain a `GpuContext` at all.

Four consequences, all binding:

1. **The four production internals stay `pub(crate)`.** `compact::qualify`,
   `cull::page_cull`, `residency_encode::page_visible`, and
   `instance::face_visible` widen from `pub(super)` to `pub(crate)` and no
   further. `pub(crate)` is crate-internal; it is not public API and carries no
   stability promise.
2. **A `pub(crate)` diagnostic entry point could not be called from the
   example at all.** The diagnostic's own entry points therefore have to be
   `pub`. What becomes public is the diagnostic's surface — a census, a ladder,
   a parity report — never a production internal.
3. **That public surface is behind the `diagnostics` feature.** Without
   `--features diagnostics` the crate's public API is unchanged, which is what
   keeps a measurement tool from widening a shipped contract. `lib.rs` gates
   the `pub use` with `#[cfg(feature = "diagnostics")]`, and `visibility/` is
   gated the same way.
4. **Every test that needs a production internal is a unit test inside `src/`.**
   The parity assertions therefore live in `visibility/parity.rs`'s own
   `#[cfg(test)] mod tests`, not in `crates/render/tests/`. Every `gpu/*` module
   already uses that shape.

Feature gating in the example: `cost_attribution.rs` is **not** wholly
`#[cfg(feature = "gpu")]`, because the diagnostic's point is to run without a
GPU. It is wholly `#[cfg(feature = "diagnostics")]`, and the section 10 call
site inside it carries its own `#[cfg(feature = "gpu")]`, printing
"skipped: gpu feature not enabled" when absent. `page_residency_bench.rs`
already relies on `cfg(feature = "gpu")` resolving against `blockscope-cli`'s
own feature, so this pattern is established.

**The zero-API alternative, recorded.** `cull.rs` already solves this problem
the other way: `finer_cells_close_faces_on_a_real_build` is a `#[cfg(test)]`
diagnostic driven by `BLOCKSCOPE_CULL_SCENE`, run through `cargo test` with
`--nocapture`. That keeps everything crate-internal and adds no public API at
all, at the cost of no JSON output, no flag parsing, and no `--section`
filtering — which a ten-section report with three cameras, three spacings, and
three predicates badly wants. The feature-gated route is chosen; the env-gated
unit-test route is the fallback if the feature is judged too much surface.

## Code Style

Rust, `rustfmt`, 4 spaces, `snake_case` functions and variables, `PascalCase`
types, max width 100, `//` comments that explain intent, no emoji. Domain
comments may be Chinese; identifiers stay English.

```rust
/// Depth at which a buffer cell's rays are first blocked, or `f32::INFINITY`
/// when any part of the cell is not covered by an occluder.
fn first_block_depth(cell: &CoverageCell) -> f32 {
    if cell.sub_samples.iter().any(|depth| !depth.is_finite()) {
        return f32::INFINITY;
    }
    cell.sub_samples.iter().copied().fold(f32::NEG_INFINITY, f32::max)
}
```

## Algorithm

### Occluder grid

The occluder flags live in `Cell::flags`, the same array as the counter tables,
so the per-block footprint stays at `size_of::<Cell>()` and no second per-block
grid exists. The bits are `opaque_full_cube`, `cutout`, `translucent`, and
`non_air`. The block loop mirrors `cull::collect_region`:
`region.states.iter()` runs x fastest, then z, then y, with `region.origin` and
`region.size`. Flags come from `ColorBlockCatalog::resolve(state)` and
`BlockModel::occludes`, the production predicate, so the numbers are comparable
with `wallPages`.

### Per-block cell and its budget

```rust
#[repr(C)]
struct Cell {
    /// Six 10-bit counters: three layers crossed with two record classes.
    counts: u64,
    /// Quads per face group: six axis groups plus the unassigned group.
    face_counts: [u16; 7],
    /// opaque_full_cube, cutout, translucent, non_air.
    flags: u8,
}
```

The fields sum to 23 bytes; `size_of::<Cell>()` is 24 because of the `u64`
alignment. **The budget is computed from `size_of`, never from field sizes**,
and a unit test asserts `size_of::<Cell>() == 24` so a future field cannot
silently inflate the diagnostic's footprint.

**Why `u16` and not `u8`.** A `u8` table would need a proof that no block emits
more than 255 quads into one face group, and no such proof exists:

- `BlockModel::quads` is an uncapped `Vec<ModelQuad>` (`crates/mesh/src/model.rs`).
- `MAX_STATE_QUADS = 32` is an instancing-eligibility threshold, not a model
  limit: `state_table.rs` marks a state `arena_only` when it is exceeded, and
  the quads are still emitted.
- `MeshLimits::max_quads` bounds a whole mesh, and `PageCapacityHint` bounds a
  page, not a block.

"No current fixture exceeds 255" is an observation, not a bound, so `u8` is
rejected. Overflow past 65535 is an immediate error: never a silent saturation
and never a truncation.

| Cap | Cells | `Cell` array at 24 B | Covers |
| --- | --- | --- | --- |
| **2^24 (default)** | 16.78M | **384 MiB** | `000001` (9.39M cells, 216 MiB) |
| 2^25 | 33.55M | 768 MiB | headroom |
| 2^26 | 67.11M | 1.5 GiB | `000002` (50.65M cells, 1.16 GiB), explicit flag |
| 2^28 | 268.4M | 6 GiB | refused as a default |

### Memory accounting: logical size against process allocation

**`--max-cells` bounds the `Cell` array and nothing else.** It is a guard on one
structure, checked before allocation from the computed logical size. It is not
a promise about the process, and the report must never present it as one.

The diagnostic holds much more than the cell array. For `000001` the expected
shares are roughly: cell array 216 MiB, parsed scene about 100 MB, one
streaming mesh chunk of 32 pages about 75 MB, coverage buffers about 30 MB, and
with `--jar` a material snapshot the docs put near 227 MB plus decoded textures
capped at 256 MiB. A 384 MiB cap therefore does not mean "this tool uses
384 MiB", and a reader who is not told that will draw the wrong conclusion.

The report separates two numbers and never adds them together:

- **Logical size**, per structure: `capacity() * size_of::<T>()`, **not**
  `len() * size_of::<T>()`, because a `Vec` grown by doubling can hold twice its
  length. Structures reported: cell array, coverage sub-sample buffer, per-cell
  coverage buffer, per-block visibility bits, the streaming mesh chunk, and the
  pyramid level arrays.
- **Actual process allocation**, measured rather than computed: peak working
  set and private bytes from `GetProcessMemoryInfo` on Windows and
  `/proc/self/status` `VmHWM` on Linux, with "not measured" on other platforms.
  `docs/performance-preview.md` already reads `PeakWorkingSetSize` and
  `page_residency_bench.rs` already calls `GlobalMemoryStatusEx`, so the helper
  has precedent.

The report also prints the **ratio of process peak to cell-array logical size**,
which is the number that says whether the array dominates or is a minor share.

Checkpoints, each printing both numbers: after parse, after the grid build,
after mesh attribution, after each camera's coverage buffer, and after each
pyramid level.

Two printed caveats: with `--jar`, the material snapshot and decoded textures
are a large share of the process peak and are **not** the diagnostic's own
cost; and the peak is process-wide, so it includes the parsed scene, which the
diagnostic does not own either.

`故宫.litematic` is 5120 x 256 x 6656 = 8.7e9 cells and stays out of scope: its
problem is page coverage and selection cost, not occlusion, and it needs a
different diagnostic.

### Coverage buffer

The camera is orthographic, so the rays are a 2D lattice over the plane
spanned by `camera.right()` and `camera.up()`. The buffer covers the projection
of the scene bounds at `--sample-spacing` `s` world units (default 0.5 block),
and each buffer cell holds `k x k` sub-samples (`--sub-samples`, default 4), so
the sub-sample lattice spacing is `s / k`.

For every occluder block, and for every sub-sample whose ray intersects the
block's unit cube (a slab test, exact for an axis-aligned box), record the
block's **far** depth as the minimum over the occluders covering that
sub-sample.

A buffer cell is **uncovered** when any of its `k x k` sub-samples has no
occluder; otherwise `first_block = max over its sub-samples of that minimum`.

#### Numeric path

Depths are stored **camera-relative**: the scene's nearest depth is subtracted
before anything is written, so magnitudes stay within the scene diagonal rather
than within world coordinates. `f32` is the main path.

Integer block units are rejected as a comparison basis: the quantity is
camera-space depth, and a block's projected depth is not integral once the
camera turns. `EPS` is therefore a tolerance, and it scales:
`max(1e-3, depth_span * 1e-6)`, because a fixed `1e-3` falls below `f32`
resolution once a scene spans tens of thousands of blocks.

`f64` is a reference implementation behind `--depth-precision f64`. The
differential test between the two paths checks **wrong culls specifically**,
not overall agreement: `f32` may retain more geometry than `f64`, but it must
never hide a block that `f64` proves visible. That is the property conservative
culling exists to guarantee, and an agreement rate does not measure it. The
test also reports how many cells fall inside a band around `EPS`.

### Visibility test

For a block with near depth `n` (the smallest camera-relative depth over its
eight corners) and projected footprint `F`:

```text
hidden  <=>  for every buffer cell B intersecting F:  first_block(B) < n - EPS
visible <=>  not hidden
```

Why this is **not** a conservativeness proof: any point `p` of the block
projects into some buffer cell `B` of `F`, and `first_block(B) < n` means every
sub-sample of `B` has an occluder whose far depth is below `n`. That does not
establish that `p`'s own ray is blocked: `p`'s ray can pass between two covered
sub-samples through a gap narrower than `s / k`. Per-sub-sample intersection is
not area coverage.

So this is a **sampling test with a bounded error**, not a guarantee. What is
measured: at the validated default resolution, on the current oracle test set,
the false-cull count is zero. What is not claimed: that the algorithm is
conservative for every scene and every resolution. Coarser lattices are known to
make false culls, and one such case is pinned as a regression fixture so the
limitation cannot disappear silently. Every report must state which of the two
claims it is making.

The residual error is bounded by the sub-sample spacing, and the visible count
is **not monotone in spacing**: a coarser lattice needs more sub-samples covered
per cell, which makes each cell harder to block, while it also needs fewer cells
satisfied, which makes a block easier to hide. The two effects pull opposite
ways, so no monotonicity invariant exists for this design.

The default is `CoverageOptions::VALIDATED`, 0.5 world units per cell with 4
sub-samples, so the sub-sample spacing is 0.125. `EXPERIMENTAL_FINE` at 0.25
and 4 sub-samples is available at four times the buffer memory; it is not the
default because the validated one already measures zero false culls and the
finer one has not been measured on a real scene.

A block counts as **in frustum** when its projected box intersects the viewport
`[0, width] x [0, height]` in internal pixels, the test
`residency_encode::page_visible` uses, minus that function's three-block page
margin.

### Per-block attribution

The mesh is camera-independent, so it is built once and attributed once. For
every quad, take `MeshPage::quad_positions` and `MeshPage::quad_normal`, and
attribute it to the block `floor(centroid - 0.5 * normal) + page.origin`.
Stepping back along the normal keeps a face on a block boundary with the block
that owns it rather than with its neighbour.

The counter table's six counters are three layers (`Opaque`, `Cutout`,
`Translucent`) crossed with two record classes; accumulation aborts if a
counter would exceed 1023. The face-group table is what makes draw calls,
state changes, and the backface bucket computable: for any camera exactly three
of the six axis groups face away, so the backface drop is a sum over three
counters and needs counts, not just a non-empty mask.

Every camera, spacing, predicate, and granularity combination is then a pure
aggregation over these tables, which is what keeps a ten-section report
affordable.

### Record classes

With the `gpu` feature, the record class comes from production
`compact::qualify`, reached through `pub(crate)`. Without it, the diagnostic
approximates: a quad is **compact-eligible** when `QuadPositions` is
`Grid { scale: 16 }` and `QuadNormal` is `Axis`. That omits `qualify`'s
planarity, rectangularity, non-zero-extent, `i16` origin-range, and UV checks,
so it is an **upper bound** on eligibility and therefore an **underestimate** of
bytes; the report labels every such row.

Bytes are 32 for compact-eligible and 92 for fallback, the two strides in
`residency.rs`. Without `--jar` the colour catalogue puts every quad in the
compact class, so section 6 prints "not applicable" and says why.

### Pyramid

Level `L` uses coarse cells of `2^L` blocks per axis. `211` is not a multiple of
`2^L`, so the coarse grid is padded with air to `ceil(211 / 2^L)`.

**Visual downsampling and occluder eligibility are separate rules, and they
must stay separate.** A voted material may be rendered; it may never be used as
an occluder.

Three **visual** rules, all deterministic:

- **`majority`**: the most frequent state among the `2^(3L)` children, ties
  broken by the state's canonical ordering.
- **`opaque-majority`**: when at least half the children are opaque full cubes,
  emit one fixed placeholder opaque full cube; otherwise `majority`.
- **`material-class`**: map every child state to a small class (opaque cube,
  cutout, translucent, partial model, fluid, air), vote on the class, then emit
  the most frequent state within the winning class. This is the rule that tests
  whether a class-level summary collapses a solid interior better than a
  state-level vote.

One **occluder** rule, conservative and fixed:

- **`all-children-opaque`**: a coarse cell is an occluder only when **every**
  one of its `2^(3L)` children is an opaque full cube. Never "most children".
  Majority voting on a coarse cell of stone with a doorway in it would invent a
  solid occluder that does not exist and would cull geometry behind a door that
  is genuinely visible.

Each level builds a real `Scene` at the coarse resolution and meshes it with
`build_mesh_streaming_with_options`, so the measurement uses the production
mesher and its hidden-face culling rather than an estimate. The coarse level
gets its own occluder grid, built with `all-children-opaque`, and its own
coverage buffer. Each level's cell array is freed before the next level is
built, and the memory checkpoints record that.

The report prints the coarse occluder fraction per level. On `000001` that
fraction is expected to collapse toward zero at `L >= 1`, which is itself a
finding: **the pyramid's value on a material catalogue would come from the mesh
collapsing, not from coarse occluders**, while a build with solid stone walls
keeps coarse occluders at every level.

## Report Sections

Each section prints the hypothesis ids it settles.

### 1. Census (H1, H2, H4)

Dimensions, blocks, non-air blocks, distinct states, pages, quads by layer,
quads per block, and the occluder fraction under all three predicates. Also
the measured `wallPages` equivalent: pages whose six 16x16 faces are entirely
opaque full cubes, computed with the same rule as `cull::PageGraph`, so the
report shows `0 of 2,744` from its own data instead of citing the docs.

### 2. Granularity ladder (H1, H2, H3)

Rows are granularities; a cell is kept when any block inside it is visible.

| Granularity | Visible units | Submitted triangles | Draw calls | State changes | Culling CPU ms | Resident bytes | Fits 2,358 MB | Predicted GPU ms |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| region 256x64x256 | | | | | | | | |
| page 16^3 | | | | | | | | |
| cell 8^3 | | | | | | | | |
| cell 4^3 | | | | | | | | |
| block 1^3 | | | | | | | | |

Column definitions, all derived from the face-group table:

- **Visible units**: kept cells at that granularity.
- **Draw calls**: one per kept unit per non-empty face group that survives
  `dot(normal, forward) < 0`, which is the loop `backend::draw_compact_pages`
  runs today.
- **State changes**: one region-uniform bind-group set per kept unit plus one
  pipeline set per draw. The atlas is one texture bound once, so material state
  changes are zero by construction; the report says so rather than leaving a
  column of zeros unexplained.
- **Culling CPU ms**: the diagnostic's own cost to produce the kept set at that
  granularity. Implementation-specific, and the report says so.

The region rung uses the production `REGION_BLOCKS = [256, 64, 256]` from
`frame.rs`, which makes `000001` exactly four regions. That is the honest
baseline for the frame session, and it is the point of the row.

"Predicted GPU ms" divides submitted triangles by the 300M triangles per second
measured in `tasks/3d-interactive-engine-feasibility.md`. It is an order of
magnitude, not a promise, and the report footnotes that the residency rows in
`docs/performance-interactive.md` are not linear in quads (3.7 ms per million
quads between the 512 MB and 1024 MB rows, 8.1 ms per million between 1024 MB
and 2048 MB). `tasks/gpu-geometry-cost-calibration-spec.md` replaces this column
with measurements.

The section prints three lattice spacings so the conservative error bar is
visible: a coarser lattice dilates less precisely and must cull no more.

#### Culling granularity is not drawing granularity

The ladder answers two different questions and must not be read as one:

1. **Which geometry needs drawing?** Answered by the submitted-triangle column,
   and it improves all the way down to block granularity.
2. **How is that geometry submitted cheaply?** Answered by the draw-call and
   state-change columns, and it gets worse as the unit gets finer.

These are separable. A block-level visibility decision does not require a
block-level draw: the existing shape can compute visibility per block, keep
geometry organised per page, and skip hidden blocks inside a page through a
per-block visibility mask in a storage buffer, which is the mechanism the
block-state side table already uses. A low triangle count beside a million draw
calls therefore does not rule block granularity out; it rules out *one draw per
unit*.

The diagnostic records this as a design direction. It implements neither the
mask nor a finer unit: that is a later slice, chosen by these numbers.

#### The pipeline-set observation, and its non-goal

`draw_compact_pages` sets the pipeline inside the per-page loop, so pipeline
sets scale with pages times face groups, and grouping draws by face group across
pages would collapse that to six pipeline sets at the same draw count. The
State changes column exists to make the count visible.

**Non-goal, stated so the number is not over-read.** A count of API calls is not
a cost. CPU call cost, command-buffer encoding cost, and GPU execution cost are
three different things, and this diagnostic measures none of them. The column is
a statistic; whether grouping draws is worth doing is a separate A/B benchmark
with its own spec, and the optimisation is explicitly **not** part of this task.

### 3. Drop-reason waterfall (H2, H5, H7)

The most important section: it ranks the levers.

```text
All Quads
   |
   v
Frustum Culling
   |
   v
Occlusion Culling
   |
   v
Backface Culling
   |
   v
Submitted Geometry
   |
   +-- < 0.25 px
   +-- < 1 px
   +-- >= 1 px
```

| Stage | Quads remaining | Quads dropped | Share of all | Share of previous | Triangles saved | Cumulative CPU ms | Incremental CPU ms |
| --- | --- | --- | --- | --- | --- | --- | --- |
| all quads | | | | | | | |
| frustum | | | | | | | |
| occlusion | | | | | | | |
| backface | | | | | | | |
| submitted | | | | | | | |

Then the submitted set split three ways: projected area below 0.25 pixel, below
1 pixel, and at or above 1 pixel; and split by layer. Projected area is the
shoelace area of the four `camera.project` corners.

**The CPU columns are why this section is worth more than a discard rate.** A
stage that discards 40 percent of the quads while costing more CPU than the GPU
work it removes is a net loss, and a discard rate alone cannot show that. The
report therefore prints triangles saved and CPU milliseconds side by side and
**deliberately does not compute a ratio**: that would need a
triangles-per-millisecond coefficient, which the calibration deliverable shows
is not constant.

**Caveat printed with the table.** The frustum and backface stages are cheap
and their cost is representative. The occlusion stage's incremental time is the
cost of *this* coverage-buffer implementation, which is not what production
would run; it is an existence proof that a ray-based cull is affordable at this
size, not a budget for one.

The waterfall runs at block granularity, which is the finest and therefore the
most optimistic rung. Section 2 shows what each coarser rung actually realises.

### 4. Depth distribution (H8)

Three sequences (attributed, visible, submitted) bucketed by **camera-space
depth**, the mean of a block's eight corners' `(p - c) · f`. A world-axis
histogram is printed alongside it for comparison and is explicitly not a
visibility measurement: at yaw 45 / elevation 30 no world axis is the view
direction, so a world-X histogram cannot answer a depth question.

If visible quads are concentrated near the camera and fall away with depth,
occlusion is doing real work and a finer cull unit is worth its cost. If they
are flat across the depth range, the visible set is volumetric and no occlusion
test can thin it much.

### 5. Per-page waste (H9)

For every page: quads, visible blocks out of 4,096, and quads submitted per
visible block. Report p10, p50, p90, and max of that ratio, plus the count of
pages under 1 percent visible and the quads they submit. That last number is
the direct measure of what a finer cull unit would save.

### 6. Record classes and bytes (H1, H6, H7)

Compact-eligible against fallback, per layer, in quads and in bytes at 32 and
92, for the whole scene and for the submitted set. With `--jar` this is where
the 11.2 GB textured requirement becomes an arithmetic row instead of a
citation. Without `--jar` it prints "not applicable" and the reason. With the
`gpu` feature the classification is production `qualify` and the rows are
exact; without it the rows are labelled as an upper bound on eligibility.

### 7. Pyramid ladder (H10)

Levels 0 to 3, three visual rules, one occluder rule:

| Level | Visual rule | Blocks | Pages | Total quads | Visible quads | Resident bytes | Coarse occluder fraction | Projected pixels per coarse cell |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |

"Projected pixels per coarse cell" is the fidelity cost, and it is the number
the LOD product decision turns on. "Coarse occluder fraction" is what
separates the two reasons a pyramid could help: fewer quads to submit, and
fewer units to cull.

The report notes that `000001` is uniform noise, for which
`docs/performance-interactive.md` already measured that 8 pixels per page is
indistinguishable; that measurement does not transfer to a build with doors and
window frames, which is exactly why the occluder rule is conservative and the
visual rule is not.

### 8. Non-geometry costs and memory (H11)

Staged timings of the diagnostic's own work and of the mesher: parse,
occluder-grid build, coverage-buffer build, visibility query, mesh, and
milliseconds per page. Compared against the staged rows already in
`docs/performance-interactive.md`. This is what rules the CPU side in or out.

The same checkpoints carry the memory columns from the accounting section:
logical size per structure, measured process peak, and the ratio between them.
A row that reports only one of the two is a bug.

### 9. Predicate sensitivity (H4)

Sections 2 and 3 repeated for `opaque` (production), `opaque+cutout`, and
`opaque+cutout+translucent`. The last two are brackets, not candidates: cutout
quads have alpha holes and translucent quads are see-through, so treating them
as occluders can hide geometry that is genuinely visible. The report says so.

### 10. Production parity (H12)

The diagnostic's classifiers are approximations of production code, so the
report can be internally consistent and still wrong about the pipeline. This
section compares each classifier against production on the same scene.

**Positive is defined per classifier as "the diagnostic decides to remove or
compact".** It is not uniformly "visible" or "hidden", because that would make
the same disagreement a false positive under one reading and a false negative
under another, and the statistics would hide the risk instead of naming it.
With that definition a false positive always means the same thing: **the
diagnostic is more optimistic than production.**

| Classifier | Positive | Production side | False positive means | Danger |
| --- | --- | --- | --- | --- |
| Record class | diagnostic says compact-eligible | `compact::qualify` | diagnostic says 32 bytes, production says 92 | **understates resident bytes**, so H1 looks better than it is |
| Visibility | diagnostic says hidden | `cull::page_cull` page-graph BFS | diagnostic hides a page production keeps | **understates submitted triangles**, so H2 and H3 look better than it is |
| Frustum | diagnostic says outside the viewport | `residency_encode::page_visible` | diagnostic drops a page production keeps | understates the wanted set |
| Face group | diagnostic says culled | `instance::face_visible` | diagnostic drops a group production draws | understates draw calls |

For each classifier the report prints **TP, FP, TN, FN**, the raw count of
decision differences, and the same four broken down by layer, next to the
danger description above. Both the counts and the plain-language difference are
printed, so no reader has to reconstruct the risk from the terminology.

For visibility and frustum, production is the conservative side, so the
assertion is one-directional: **every page production keeps must also be kept by
the diagnostic.** For the record class, production is the stricter side, so the
assertion is the opposite: **every quad production compacts must also be
compact-eligible in the diagnostic.** Any violation is printed with the
offending quad or page.

With the `gpu` feature on, the record class uses production `qualify`, and this
section additionally reports how far the `gpu`-less approximation would have
been. That number is what tells a reader how much to trust a CPU-only run.

The brute-force oracle in the testing strategy covers the visibility classifier
against ground truth; this section covers it against production, which is a
different question and catches a different class of error.

#### Scene for the parity comparison

A synthetic scene is primary, and it is built to exercise the production
classifiers' actual branches rather than to look like a typical build:

- **full opaque cubes** — occluder eligibility and the compact path,
- **stairs** — non-full-cube models,
- **glass** — the translucent classification boundary,
- **leaves** — cutout classification and alpha holes,
- **water** — translucent with float positions, which is the fallback record
  class,
- **plants** — non-cube models with off-grid positions.

`四边形大宗` is a supplementary real-build case: it has glass, repeaters, and
stairs, and it lacks fluids and plants, so it cannot be the only coverage.

## Testing Strategy

Unit tests, all CPU, no fixture files. Every test that touches a production
internal is a unit test inside `src/`, because an integration test is a separate
crate and cannot see `pub(crate)`.

1. **All air.** Every block is visible.
2. **Solid occluder cube.** Interior hidden, shell visible, counts exact.
3. **Oracle cross-check, asserted only at the validated resolution.** Random
   grids (6^3, fixed seeds, 30 to 70
   percent occluders, several yaw and elevation pairs). The oracle casts thin
   rays through 6x6x6 sample points per block and calls a block visible when
   any ray is unblocked; that oracle can under-report visibility but never
   over-report it. Assert **every block the oracle proves visible is also
   visible in the diagnostic, at `CoverageOptions::VALIDATED` only**. The claim is narrow by design: a measurement on the current test set, not a proof that the algorithm is conservative. For every other `(sample_spacing, sub_samples)` pair, record the false-cull count, the oracle-visible count, and the rate; no zero-false-cull assertion is made outside the validated resolution, because coarse lattices genuinely make false culls.
4. **Spacing sensitivity is recorded, not monotone.** At three spacings, record
   the visible count, the hidden count, the oracle-visible count, and the false
   culls. No monotonicity assertion exists, because the invariant does not hold
   for this design: a coarser lattice needs more sub-samples covered per cell,
   which makes each cell harder to block, while it also needs fewer cells
   satisfied, which makes a block easier to hide. The one invariant that is
   asserted is that no block is both visible and hidden.
   - **A pinned known error.** One coarse-resolution false-cull case is asserted
     to exist, so the limitation stays visible. If a later change makes the
     coarse lattice safe, the test fails and the fixture must be updated
     deliberately rather than the limitation disappearing silently.
5. **Frustum.** A block outside the viewport is never counted visible.
6. **Slab test.** Ray against an axis-aligned unit cube, inside, outside, and
   grazing.
7. **Attribution invariant.** On a synthetic scene with partial blocks, the sum
   of the counter table equals `MeshStatistics` per layer, and the face-group
   table sums to the same total.
8. **Cell layout.** `size_of::<Cell>() == 24`, so the documented budget stays
   true when a field changes.
9. **Counter overflow.** A block with more than 1023 quads in one class, and a
   block with more than 65535 quads in one face group, both fail loudly rather
   than wrapping, saturating, or truncating.
10. **Waterfall is exhaustive.** The buckets sum to all quads, and the stage
    timings are non-negative and cumulative.
11. **Projected area.** A camera-facing quad at a known scale has the expected
    shoelace area.
12. **Pyramid.** Downsampling a uniform scene is idempotent; the padded coarse
    block count is `ceil(n / 2^L)^3`; the coarse scene's attribution invariant
    holds; the three visual rules agree on an all-opaque input; and
    `all-children-opaque` marks a coarse cell with one air child as a
    non-occluder, which is the test that pins the conservative rule.
13. **Per-page waste.** A page with one visible block reports 4,096 blocks and
    one visible.
14. **Numeric differential, wrong culls.** `f32` and `f64` classifications on
    random grids are compared for **wrong culls**: no block that `f64` proves
    visible may be hidden by `f32`. Overall agreement is reported but not
    asserted, and the population of the band around `EPS` is reported.
15. **Memory accounting.** Logical size is computed from `capacity()`, not
    `len()`: a test builds a `Vec` with a known spare capacity and asserts the
    reported logical size uses the capacity. A second test asserts the
    cell-array cap is enforced before allocation, by passing a scene above the
    cap and expecting a refusal rather than an allocation.
16. **Parity, gpu-gated, unit test.** The four one-directional assertions in
    section 10, on the synthetic scene described there, so every record class,
    every layer, and every production branch is exercised. This lives in
    `visibility/parity.rs`'s own `#[cfg(test)] mod tests`, not in
    `crates/render/tests/`.
17. **Feature gating.** The crate compiles and its tests pass with no features,
    with `diagnostics`, and with `diagnostics,gpu`; the example compiles under
    `diagnostics` and under `diagnostics,gpu`. A `pub` item that should not
    exist without `diagnostics` is a failure.

Integration: none against private fixtures. The example is the only path that
reads `fixtures/private`, and it prints its own numbers.

## Boundaries

- **Always:** the diagnostic changes no rendered image and no default of
  `render`, `animate`, or `serve`; every number is recorded with the command
  that produced it; `tasks/todo.md` is updated; existing GPU parity tests stay
  green; the conservative direction is stated next to every count; a
  measurement tool reports its own memory use; the budget is derived from
  `size_of`, not from field sizes; logical size and process allocation are
  reported separately and never summed.
- **Approved with constraint:** moving `opaque_full_cube_predicate` into
  `visibility/grid.rs`, and widening `compact::qualify`, `cull::page_cull`,
  `residency_encode::page_visible`, and `instance::face_visible` from
  `pub(super)` to `pub(crate)`. All five are crate-internal; none becomes
  public API; none changes behaviour; the existing GPU parity tests are the
  gate.
- **Ask first:** raising the default `--max-cells`; adding a GPU timing pass to
  this diagnostic; adding any `pub` item outside the `diagnostics` feature;
  moving the diagnostic to the env-gated unit-test route instead.
- **Never:** implement LOD, impostors, a mip pyramid, a real cull, or the
  pipeline-grouping optimisation in this slice; use a voted visual material as
  an occluder; change CPU goldens; copy Sodium code; commit private fixtures or
  client jars; claim a frame rate from this diagnostic; conclude that an API
  call count is a performance cost; present the cell-array cap as the process's
  memory use. It counts geometry; it does not time anything.

## Success Criteria

- All twelve hypotheses have a printed number that kills or confirms them, for
  the three default cameras.
- The waterfall buckets sum to the quad total, and both tables equal
  `MeshStatistics` per layer.
- Tests 3, 14, 15, 16, and 17 pass, and test 8 pins the cell layout.
- The rows land in `docs/performance-interactive.md` under a new subsection
  with the command.
- **Decision rules, fixed in advance.** Taking the submitted set at the
  production predicate and `s = 0.5`:
  - **H3, granularity.** If block-granular submitted triangles are within the
    5M-triangle budget while page-granular are at least 6x that, the next slice
    is a finer cull unit with page-level draws and a per-block visibility mask,
    not a better predicate. If the block row's draw calls exceed 10^6, one draw
    per unit is ruled out and the mask approach is the only survivor. The two
    questions stay separate in the report.
  - **H4, predicate.** If adding cutout to the occluder set changes the
    occluded count by more than 2x, the predicate is a real lever and worth a
    fix on its own.
  - **H8, depth.** The histogram is camera-space, not a world axis. If more
    than 90 percent of visible quads lie in the front half of the camera-space
    depth range, occlusion is a strong lever. If they are flat across the range,
    the visible set is volumetric and only a coarser representation or a
    raymarcher remains.
  - **H10, pyramid.** If level 1 or level 2 total quads are at most 5M at a
    projected coarse cell of 16 pixels or less, the mip branch is viable and
    needs the maintainer decision the impostor study is already waiting on. If
    the three visual rules disagree by more than 10x, the rule is the design
    question, not the pyramid. If the coarse occluder fraction is near zero at
    every level, the pyramid helps this scene only by collapsing the mesh, and
    a real build must be measured before the occluder half of the claim is
    believed.
  - **H11, CPU.** If milliseconds per page or the graph build dominates the
    frame budget, the next slice is CPU-side and this whole diagnostic was
    measuring the wrong thing.
  - **H12, parity.** Two different questions, kept apart.
    - *Classifier gate.* Record class and face group must satisfy their
      one-directional rules, and both do: 11 approximation false positives, none
      of them in a direction that hides a produced compact quad, and zero
      face-group differences.
    - *Cross-granularity report.* Production's page visibility and the
      diagnostic's block visibility answer different questions, so no subset
      relationship is expected between them. The confusion matrix is reported as
      observed disagreement and marked `NOT COMPARABLE - GRANULARITY MISMATCH`;
      it is **not** a gate, and no claim is made that visibility parity passes.
    - *Report path.* With the `gpu` feature the byte rows are produced by
      production `compact::qualify`; the report verifies this at run time by
      checking that its compact-quad count equals production's, and records that
      an independent parity proof for that path is not applicable because it is
      the same implementation.

## Open Questions

1. Should the `material-class` visual rule use the renderer's existing layer
   split as its classes, or a finer set that separates fluids from partial
   models? The rule's value depends on whether the collapse comes from
   merging within a layer or across layers.
2. Is a `diagnostics` cargo feature the right amount of surface, or should the
   diagnostic take the env-gated unit-test route that `cull.rs` already uses
   (`BLOCKSCOPE_CULL_SCENE` plus `--nocapture`) and add no public items at all?
   The feature keeps JSON output and flag parsing; the unit-test route keeps
   the crate's API completely unchanged.

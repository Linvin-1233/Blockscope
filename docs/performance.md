---
title: "Streaming, banded PNGs, and DDA"
description: "Measurements by build and contributor, including rejected CPU optimizations."
---

This archive covers CPU streaming, projection, scheduling, banded PNG output, and DDA experiments. Measurements apply to the stated builds and inputs; they do not define current defaults or hardware requirements. The banded PNG and DDA results were supplied by contributor P1r2y. Current measurement procedures are documented in [Backend selection and timing](/backend-selection).

Earlier experiments: [CPU and memory](/performance-cpu-history) · [GPU, video, and SIMD](/performance-baselines-history) · [Interactive geometry](/performance-geometry-history) · [Page residency](/performance-interactive-history).

## Overhanging block models and CPU streaming

Windows x64, Rust 1.100 MSVC, release with `gpu`, 2026-12-27. The private
`000001` input and 26.2 client assets use 4096² output, SS1, 12 threads,
explicit CPU, nearest filtering, `--stream-mesh auto` and `--force-limits`.
Each full-scene entry is one fresh process, run serially; these are observations,
not stable percentage estimates. The official release uses its own build and dependencies.

| Configuration | CLI total s | Mesh s | Render s | Peak working set MiB |
| --- | ---: | ---: | ---: | ---: |
| Official v0.5.2 | 20.7656 | 4.1575 | 13.4942 | 921.1 |
| Before repair: full mesh | 36.1158 | 13.7792 | 19.7477 | 11385.9 |
| Boundary-page prepass | 36.1556 | 12.9769 | 19.8152 | 934.0 |
| Candidate-cell prepass | 28.2456 | 6.2750 | 18.6819 | 935.3 |
| Early backface rejection | 25.3463 | 5.6339 | 16.4928 | 938.5 |
| Rounded-origin memo, memory preserved | 28.5210 | 5.8923 | 18.7906 | 931.5 |
| Resident CPU workers | 86.1735 | 16.1313 | 33.7855 | 935.8 |
| Resident workers, instrumented attribution capture | 25.1145 | 4.9328 | 16.7238 | 938.5 |

These rows are historical observations from different measurement windows, not
a contemporaneous paired benchmark. In particular, the 86.1735 s observation
does not by itself establish a threefold worker regression; see the attribution
audit below.

The overhang admission check in the baseline forced complete-mesh preparation even for scenes containing only base blocks. The retained streaming implementation computed bounds from resolved models without retaining the complete mesh. The boundary-page-only attempt recovered memory
but not time, so it was rejected for the default path. Candidate-cell surface
evaluation is the retained default. Greedy merging still checks candidate pages
because its near-integer tangent snapping can change the emitted bounds.

All experimental builds in this table produced identical PNG bytes and
130,382,148 triangles. The official release has different geometry and output.
The kernel investigation below isolates costs, but does not apportion the full timing gap.

A separate synthetic 64×32×64 input, at 256² SS1 and the same CPU settings,
uses air, stone, oak signs, banners and glass. One warmup per binary followed by
three alternating measured pairs gives CLI total medians 224.7 → 196.9 ms,
with ranges 223.7–227.9 and 188.5–217.4 ms. All six PNGs match. Peak medians
106.3 → 106.9 MiB show no memory win at this scale: the geometry fits one
32-page build chunk. This is not a substitute for the full-scene measurement.

Commands, binary/input hashes, per-run logs and results are retained locally
under ignored `out/perf-replay-20261227-132629/` and
`out/perf-stream-fix-20261227-133815/`. Focused CLI regressions cover full/streamed
framing and PNG parity, service streaming, pack overrides, hidden/unused
overhangs, culling, negative/page-edge coordinates, quantization and greedy snapping.

### CPU cost attribution

The recorded full-scene difference was 7.4800 s: 2.1175 s in meshing and 5.1877 s in rendering. Projection, tile rendering, and translucent resolve differed by 1.92/2.22/1.10 s. These single-run differences identify stages for investigation but do not isolate their causes.

On 2026-12-27, standalone release probes used Rust 1.100.1 MSVC, thin LTO
and one codegen unit. Preparation probes for the experimental build and v0.5.2 compiled from shared source with matching common registry dependencies. The legacy scene used a zero `entity_count`; the experimental representation used an empty entity vector. The raster probe compared CPU kernels on identical cached geometry without textures and with one thread. It did not model the complete scene.

Three repeated invocations per kernel cover grid/float geometry, billboard
modes and translated translucent geometry. The figures below are ratios of
median kernel times, not end-to-end rendering speedups.

| Isolated work | Measurement | Correctness boundary |
| --- | --- | --- |
| Decode and backface rejection | Early rejection is 3.2–4.8× faster than decode-before-cull | Accepted positions, normals and rejection counts match, including billboard controls |
| Per-sample depth | Current camera-ray plane evaluation costs 3.9–5.3× the barycentric control | The control changes depth bits and coplanar comparisons; it is not a valid rollback |
| Translucent geometry replay | Exact cached geometry is 7.9–10.2× faster than repeated `cpu_geometry` | Cache creation is excluded; it adds a 96-byte geometry entry per triangle alongside the current record |

The old projected-f32 replay control changes projected components and removes
plane information. It is also not a valid rollback. Split-stage rendering
checks match the unchanged production `render_tile` on all eight synthetic
cases; exact cached controls preserve pixels in those cases. Global caching
was not added: bounded cache lifetime and memory still require validation.

Preparation checks narrow two earlier hypotheses:

- All 440 regular-sign states resolve through pack models with equal geometry.
  First-resolution medians are 17.0626 ms in v0.5.2 and 20.3856 ms currently,
  not the December 8 result near half a second. Current pack-first precedence
  means that historical ordinary-sign legacy-atlas diagnosis no longer applies unchanged.
- The hanging-sign category is slower, 44.1941 → 122.5498 ms, but its 88 fallback
  states also change from six to fourteen quads each. This is not equal geometry
  and does not establish how much time is due to missing atlas lookup.
- A bounds-only call on the original input takes 251.1997 ms after snapshot
  preparation, versus 8.9435 ms for a packed-index scan. This one component
  measurement does not reproduce the original mesh timer; it does not explain
  the full mesh-stage gap.
- Equal-geometry meshing probes cover dense cubes, sparse cubes and uncullable
  fractional quads with build/stream and 1/12 workers. Counters and geometry
  hashes match across versions. The 12-worker stream ranges overlap, so they
  do not isolate the remaining mesh regression. `Quad` grows from 64 to 68 bytes;
  no measured fraction is attributed to that layout change.

The investigation prioritized normal rejection before vertex decoding for non-billboards, followed by eliminating repeated camera calculations and evaluating bounded exact translucent replay caches. These were candidate directions at this stage, not implemented changes or full-scene performance predictions. The investigation itself did not modify the production renderer.

Source, commands, compiler/dependency controls, per-run JSON and checks remain
under ignored `out/perf-residual-20261227-135418/`. No full 4K render was repeated.

### Early backface rejection

The retained implementation rejected backfacing ordinary faces before position decoding in both
CPU projection and GPU translucent preparation. Billboards still derive their
camera-facing geometry first, including the existing degenerate fallbacks.
No depth, precision, shading, ordering or statistics contract changes.

Release controls measure the actual before/after `project_pages`, not the
decode-only kernel above. Both use the same Rust 1.100.1 MSVC compiler,
dependencies, benchmark driver and inputs. Each process runs 64 iterations at 256² SS1
with one thread. Three measured pairs alternate executable order.

| Case | Before projection µs | After projection µs |
| --- | ---: | ---: |
| Opaque grid | 80.18 | 71.50 |
| Opaque float | 72.02 | 64.67 |
| Cutout grid | 78.46 | 68.06 |
| Cutout float | 65.78 | 62.81 |
| Translucent grid | 78.23 | 72.08 |
| Translucent float | 82.49 | 74.83 |
| Mixed billboards | 80.88 | 67.87 |
| Translated translucent | 77.54 | 69.77 |

These are medians, with some overlapping run ranges; they are not universal
speedup guarantees. All 48 stage runs retain identical image hashes,
triangle/layer/bin counts and raster counters. The unhinted-helper experiment
is also retained in the evidence; separate batches do not isolate the inline
hint's individual effect.

The original 4K CPU command completed once, as recorded in the full-scene table, with byte-identical
PNG, unchanged 130,382,148 triangles and 66,423,016 culled faces. Its streamed
project/bin timer is 3.80 s versus the earlier 4.16 s. Untouched mesh/tile
stages also moved, so the complete single-run wall-time reduction is not
attributed solely to culling.

At this stage, 54 targeted projection, renderer, golden-image, banded-output, CLI, and GPU-stream tests passed. Strict Clippy, changed-file rustfmt, and the GPU release build also passed. Evidence: ignored `out/perf-cull-fix-20261227-141556/`.

### Rounded-origin reuse under the existing memory budget

The retained change was rounded-origin reuse. Each immutable camera computed the same
`center.map(round)` once; exact local-vertex packing, binning and translucent
replay read that value. This adds 24 bytes per camera, not a scene-sized cache.
Plane depth arithmetic, rasterization, transparency ordering and the 72-byte
triangle record remain unchanged.

CPU-only release probes use one fixed allowed logical CPU, with affinity restored
before CLI runs. Three alternating pairs use identical inputs and iteration
budgets: 256 repetitions for geometry replay and 64 for 256² frame controls.

| Exact geometry replay case | Before median µs | After median µs | Before range µs | After range µs |
| --- | ---: | ---: | --- | --- |
| Translucent grid | 26.9414 | 21.5691 | 25.8492–27.2594 | 21.4746–23.7711 |
| Translucent float | 24.2695 | 21.0773 | 23.1734–24.3633 | 20.7250–21.2203 |
| Translated translucent | 24.1633 | 20.0574 | 23.0219–26.1672 | 20.0047–20.7199 |

These are `cpu_geometry` costs only, not complete-render speedups. The tiny
mixed-billboard replay kernel is effectively unchanged. All 48 final frame
controls and 24 replay controls preserve image/geometry hashes and existing
counters. Whole-tile deltas are mostly within run variance.

The final original 4K run is recorded above: PNG bytes and all triangle,
layer, culling and pixel counters match. CPU time is 144.6719 s versus the
historical 155.2812 s, but wall time is worse, so **end-to-end acceleration is
not established**. Untouched mesh/PNG timings also moved; no stable full-scene
percentage is claimed.

Depth changes were removed after ordering-sensitive controls. The dense cases
tessellate sixteen 16×16 XY planes into 32×32 cells, reversing only their Z draw
order. Both render the same image, but near-first has 1,114,112 tested samples
and 57,600 writes, versus 921,600 writes far-first.

| Measured idea | Decision |
| --- | --- |
| Fixed 1,024-vertex projection cache | Reverted: translucent-grid tile time 0.8111 → 0.9640 ms |
| AoS/SoA row-ray caches; normalized-X cache | Reverted: mixed/noisy gains and transparent-case regressions |
| Geometry inline hint; explicit camera argument | Not retained: no stable general or additive gain |
| Forced plane-depth inline plus origin memo | Reverted: sparse translucent-grid regression about 18% |
| Move the origin field behind camera parameters | Reverted: did not remove that regression |
| Outward-rounded product bound before division | Reverted despite 105,300 scalar-equivalent decisions: slower tile controls |
| Unconditional/depth-rejection-gated interpolation deferral | Reverted, including inlined-helper and concrete-plane variants: dense near-first regressed |
| Static per-triangle depth-source dispatch | Reverted: five-pair confirmation near-first 11.0981 → 11.7397 ms; far-first gains overlapped variance |
| Rounded camera origin | Retained: replay-kernel gains above, no growing cache |

The experiment required unchanged memory usage and precision, excluding a ray cache that could add 384 MiB at 4K SS1. That cache was not implemented. The 72 targeted camera, projection, renderer, golden-image, band/memory, CLI, and native GPU-stream tests passed, as did strict Clippy, changed-file rustfmt, and the GPU release build.

Evidence, rejected source variants and the final memory-preserving sources:
ignored `out/perf-depth-replay-20261227-144535/`; final executable
`memory-preserved-cli.exe`, not the earlier rejected `final-cli.exe` or
`retained-cli.exe`.

### Resident CPU workers

`blockscope-parallel` provides synchronous, borrowed batch work through Rayon
1.12. Live mesh/render pipelines with the same worker count share a lazily
started pool; the registry holds only weak references. Dropping the last handle
releases the pool. Zero/single-item work stays on the caller thread.

The change affected only CPU worker lifetime and scheduling. The 32-page mesh batches,
600,000-quad render chunks, exact depth arithmetic, ordered projection results,
transparent tie order, spill writer and bucket-read prefetch are preserved.
Banded replay retains one worker handle across its bands and buckets. Mesh
sinks and progress callbacks remain on the caller thread, without new `Send`
bounds. No scene-sized or pixel cache is added.

Fresh-process A/B uses the frozen pre-change CLI and final GPU-enabled release
binary, `--threads 12 --stream-mesh on`, 256² SS1 and the same client JAR.
Each input has one warmup per binary followed by three alternating pairs.
The synthetic single stone layer is 256×1×256 blocks, occupying 256 pages
and eight mesh batches.

| Plane stage | Before median ms | After median ms | Before range ms | After range ms |
| --- | ---: | ---: | --- | --- |
| Mesh | 44.5 | 23.2 | 36.1–69.8 | 22.6–30.9 |
| Render | 27.5 | 16.9 | 24.6–37.6 | 14.2–18.0 |
| CLI total | 540.3 | 506.2 | 471.9–661.0 | 493.9–522.9 |
| Process wall | 665.5 | 666.6 | 616.4–842.9 | 659.8–692.0 |

Only the mesh/render stage ranges separate. Overall CLI/wall ranges overlap;
do not infer a process-level percentage from the stage medians. The overhang
and forced-spill controls also preserve output but have overlapping or very
wide timing ranges. They do not establish another performance gain.

The final original 4K run is slower than the historical baseline, as recorded
above; **full-scene acceleration is not established**. The unchanged parse
stage also moved from 209.8 to 1,596.2 ms, while forced-spill CLI measurements
span below one second to over twenty seconds. These timings do not isolate
the cause of the full-scene slowdown. CPU time is 158.3594 s and peak working
set is 935.8 MiB. PNG bytes, configuration, triangle/layer/culling counts and
pixel/material counters all match the pre-change binary.

All 101 targeted tests pass: 3 worker-contract tests, 54 mesh tests, 27 renderer/
golden/band/memory tests, one native GPU-stream test and 16 CLI bounds/sign/band
tests. Coverage includes empty/single-thread work, ordered repeated batches,
second-batch cancellation with a non-`Send` sink, limit errors, panic recovery,
spilled transparency and banded output. Changed-crate Clippy with warnings
denied, changed-file rustfmt and the release GPU build pass. An initial command
timed out during compilation; the remaining checks resumed and passed.

Evidence and frozen before/after executables:
ignored `out/perf-workers-20261227-171136/`. `micro-summary.json` retains all
ranges, and `final-summary.json` records checks, output parity and limitations.
The implementation borrows architectural ideas, not source/assets, from
[Choryx](https://gitlab.com/rui-hasekura/choryx).

### Attribution of the 86-second observation

The historical CLI increase is 57.6525 s, but the increase outside the reported
parse/mesh/render/PNG timers is 31.0294 s: 53.8% of that increase. This residual
includes selection, material opening, full-palette snapshot preparation,
texture/report preparation and renderer initialization. It is **not a measured
material-loading duration**, and the old logs cannot assign all of it to work
before pool startup. The former average process CPU occupancy was 5.03 cores;
the slower observation averaged 1.83, while total CPU time increased by 9.5%.

The initial frozen-binary audit used alternating bounded controls, with identical
inputs, assets and options, rather than repeating the full render. The mixed
input is 96×32×96; the larger input doubles its height. Validation uses the
original complete input, but does not mesh or load materials. A subsequent
instrumented native attribution capture is described below.

| Control | Comparator A median ms | Comparator B median ms | Metric |
| --- | ---: | ---: | --- |
| Original input validation | Old 329.33 | New 293.54 | Process wall |
| Single-thread mixed render, five-pair confirmation | Old 190.7 | New 190.5 | Render |
| Larger mixed input, actual forced spill | Old 412.4 | New 409.2 | CLI total |
| Resource sampler, same new binary | Enabled 214.4 | Disabled 215.7 | CLI total |
| Actual forced spill CPU time | Old 1031.25 | New 1312.50 | Process CPU |

Wall/render timing ranges overlap in these controls. The initial single-thread
difference did not survive the five-pair confirmation without any code edits.
Forced spill uses `BLOCKSCOPE_TRANSLUCENT_BUDGET=1`, exercises bucket reads/
replay, and transfers the same 26.93 MiB read / 23.90 MiB written in both
versions. All rendered before/after pairs retain identical PNG hashes.
Additional 1024² controls also overlap in elapsed time; some multi-thread
controls consume more CPU after, so resident workers are not established as
universally cheaper.

The live system snapshot has normal process priority, all 12 available CPUs,
no explicit job CPU-rate cap or process power-throttling flag, and 21,872 MiB
available memory. This snapshot did not describe the system state during the historical run.
Independent clocks agree, and the resource sampler does not explain the gap.
A bounded query of the historical System and Defender event window found no
matching throttling, exhaustion or scan events; it does not exclude real-time
file filtering or other contention.

Conclusion: bounded controls do not reproduce a stable threefold regression,
but do not rule out full-size-specific or additional CPU overhead. Historical
per-phase setup and system-load traces were not collected, so no particular
background process, I/O stall or pool behavior can be named as the cause.
No rendering algorithm or worker implementation was changed. Optional CLI preparation checkpoints were added to cover the previously unmeasured stages.

#### Instrumented native attribution capture

The original 4096² SS1 command was captured once with per-phase process CPU,
I/O, memory and system-CPU samples, after validating the collector on a bounded
input. This is attribution, not a contemporaneous old/new speedup claim. The
new full-render observation is recorded in the historical table above.

| Preparation phase | Elapsed ms |
| --- | ---: |
| Material open | 134.423 |
| Full-palette snapshot | 1904.299 |
| Bounds | 216.665 |
| Texture/report preparation | 0.102 |
| Renderer initialization | 163.716 |

Bounds already belongs to reported mesh time. Excluding bounds, preparation
explains 2202.542 ms of the 2211.0 ms residual; the remaining gap is 8.458 ms.
Process CPU is 141.0781 s, averaging 5.57 active cores. The historical 33.5018 s
residual and 86-second total were not reproduced. PNG bytes and every
configuration/geometry/material/pixel counter match the frozen binary.
This rules out a claim of an established persistent threefold regression;
the exact historical blocking source is still not recoverable from old logs.

Set `BLOCKSCOPE_STREAM_TIMING=1` to emit `prepare timing:` checkpoints for
selection, material opening, snapshot, bounds, backend selection, scene
preparation and each streamed/banded renderer initialization. The existing
`stream timing:` line is retained. Diagnostics are on stderr only, allocate no
stage timer when disabled, and report elapsed time even on early material errors.
Default JSON and PNG behavior is unchanged.

After the final source edit, all 18 targeted CLI timing/bounds/sign/band tests,
CLI/new-test Clippy with warnings denied, changed-file rustfmt and the GPU release
build pass. The diagnostic-toggle test compares JSON and PNG bytes; the error
test checks that an existing output is preserved.

Evidence: ignored `out/perf-worker-slowdown-20261227-174011/`, including
`final-summary.json` and `phase-profile/000001-native-phases.profile.json`.
The files named `default-spill-*` actually describe the
larger **in-memory** control, not a spill; `forced-spill-*` is the verified
spilled control. This classification is recorded in the summary.

### Row-wise page filling: rejected candidate

An isolated candidate clipped region intersections once per X-row segment,
hoisted row/palette lookups, and used a coverage mask to preserve later-region
priority, including air. It added no scene cache or packed-index API.
The scalar implementation was restored because the microbenchmark gains did not establish an end-to-end CLI improvement.

The bounded in-memory control links both implementations into one release
process, pins that process to one logical CPU, warms both paths, then alternates
five pairs of eight complete `PageMesher` sweeps. Scenes use a 48³ base region
at negative coordinates; the overlap case adds a partially covering air mask.
Times below are milliseconds per scene sweep, not per page or full-render time.

| Case | Scalar median (range), ms | Candidate median (range), ms |
| --- | ---: | ---: |
| Dense | 5.148 (4.842–6.406) | 3.825 (3.719–5.301) |
| Mixed | 32.301 (31.612–34.613) | 30.989 (30.362–32.415) |
| Sparse | 7.037 (6.498–7.447) | 5.689 (5.537–6.450) |
| Overlap | 29.999 (29.630–31.618) | 28.121 (27.764–28.526) |

Five alternating real-CLI pairs on each of the plane, mixed, larger in-memory
and overhang controls preserve PNG bytes and every render counter, but their
end-to-end ranges overlap and do not show a consistent win. The original 4K
command was captured once, last: 26.3010 s total, 5.6057 s mesh, 17.0005 s render,
937.3 MiB peak, with the same PNG and all counters. The prior 25.1145 s observation
is not a contemporaneous control; unchanged preparation and projection phases
also moved, so this does not establish a row-fill regression either.

The candidate passed 101 focused mesh/render/GPU/CLI tests, Clippy, rustfmt and
the GPU release build. Its new edge-case test compared complete padded grids,
occlusion and non-air counts against scalar resolution across negative/clipped
pages, overlaps and later air. Both the candidate and its temporary source test
were removed rather than retaining complexity based only on microbenchmarks.
Evidence: ignored `out/perf-remaining-20261227-181417/`, especially
`refined-probe-summary.json`, `final-cli-summary.json`,
`native/000001-row-fill.profile.json` and `final-summary.json`.

## Banded CPU PNG

[P1r2y reported these results in ea29640](https://github.com/Linvin-1233/Blockscope/commit/ea2964053280fabe8144842f3af2cf7b345d9e03) on 2026-12-11 using a Windows x86_64 release build, Intel Core i5-13490F, and Rust 1.100.1. This was a separate experiment from the Ryzen 5 5500 runs.
The synthetic v7 input contains one 64×32×64 region at (-32,-16,-32).
In x/z/y order, advance a 32-bit xorshift generator (13,17,5) from
`0x42f31984` before each cell. Map the low nibble to air (0–7), stone
(8–11), oak leaves (12–13) or glass (14–15). Input SHA-256 was
`150d54f2ba99d4117c16f7f29e16eecaf4532efddc3f8b2cd56b9fdad399a37`.

Run `blockscope bands.litematic --backend cpu --width 1024 --height 1024 --supersample 2 --threads 4 --json`
with the default camera, with and without `--band-rows`. The first run and
three subsequent fresh processes per configuration rotated in order.
Peak working set was polled every 5 ms. Times are local observations, including
process startup and file output. There was other build activity on this host.

| Final rows | First ms | Next three ms | Median ms | Median peak MiB | Active pixels MiB | Opaque records replayed | Median replay ms |
| --- | ---: | --- | ---: | ---: | ---: | ---: | ---: |
| Full | 491 | 350, 333, 357 | 350 | 144.73 | 112 | 0 | n/a |
| 64 | 460 | 464, 414, 449 | 449 | 40.46 | 7 | 125,136 | 253.0 |
| 128 | 409 | 406, 408, 412 | 408 | 42.85 | 14 | 115,065 | 239.5 |

Full-frame pixel storage is calculated at assembly from color, depth and
internal RGBA8. Banded values are measured live vector capacities. The 64/128
row runs held 10,895,360 / 11,026,432 bytes of opaque record capacity.
Opaque temporary data peaked at 9,960,864 / 4,980,686 bytes, each written
and read once. Translucent records stayed in memory in these runs. The
temporary destination PNG is separate, at most 566,466 bytes in this case.
All twelve files had SHA-256
`9892f4370481c236367cb206ce0562b66eddb9d00a0a52a6e10470cf3b15cf80`.
The memory savings came with longer wall times for this scene.

The separate `band_memory` test uses a seekable file and a high-entropy
64-row source. At width 1024 and heights 257, 1024 and 2048 the encoder's
incremental heap peak was 425,088 bytes in all three runs, while compressed
files grew from 1,053,317 to 8,393,284 bytes. At 4096², ss1 and 64 rows
the pixel test measured 7 MiB against the 8 MiB ceiling. These checks exclude
full-frame consumers and do not predict whole-process memory on private scenes.

## Hierarchical DDA

The commands below apply only to historical builds. The backend and comparison tool have been removed.

The block-only DDA build tested here passed the synthetic image and admission checks. It was not consistently faster than the CPU rasterizer. The private Forbidden City schematic and client jar were unavailable for this run, so these results say nothing about that scene. See the [CLI reference](/user/cli) for current DDA support.

### Reproduction

[P1r2y's DDA report](https://github.com/Linvin-1233/Blockscope/commit/b5bf211702c9867cb0629f7b46995b94ae243e1f) lists Windows GNU x86_64, Intel Core i5-13490F, Rust 1.100.1, and revision `94e01bb` on 2026-12-12. The release CLI SHA-256 was
`77b1ac953b62455cfa364b4c3a7def292d1efe9a467a755e8b9385bf3f2f8042`.
This host used the Rust-provided linker via `RUSTFLAGS=-C link-self-contained=yes`.

```sh
cargo build --locked --release -p blockscope-cli --features diagnostics --bin blockscope --example dda_compare
target/release/examples/dda_compare --bin target/release/blockscope --synthetic
cargo test --locked -p blockscope-render --lib dda::tests::parity -- --nocapture
```

The example emits JSON lines. It rotates the three fresh child processes, runs
one warm-up per case and reports the medians of three measured runs. Each entry
below gives end-to-end milliseconds and peak working set in MiB. Time includes
process creation, reading inputs, setup, rendering, PNG output and exit.
The process peak comes from GetProcessMemoryInfo. Settings were 128², ss1,
4 threads, default camera and lighting, color catalog and 64-row bands.

| Synthetic case | CPU ms / MiB | CPU bands ms / MiB | DDA ms / MiB | DDA vs CPU |
| --- | ---: | ---: | ---: | --- |
| Two distant stones | 70.07 / 6.26 | 73.63 / 6.29 | 72.80 / 6.27 | 0 changed pixels |
| Dense 8³ stone cube | 68.91 / 6.25 | 77.33 / 6.38 | 81.22 / 6.29 | 0 changed pixels |
| Air, stone, glass and water | 70.51 / 6.30 | 74.35 / 6.42 | 77.14 / 6.28 | 0 changed pixels |
| Retained entity | 81.06 / 13.37 | 89.46 / 13.39 | Rejected | No DDA output |

All four rounds matched the original CPU PNG bytes for the banded CPU path.
The twelve admitted DDA comparisons had zero channel and coverage differences.
All four entity attempts returned `DDA_UNSUPPORTED_CONTENT` with exit 2 in
that block-only build. The [complete-scene CLI](https://github.com/Linvin-1233/Blockscope/blob/main/docs/dda-complete-scene.md)
requires successful rendering and visible pixels in the synthetic
entity case. The fixture contains a pig in air, with no opaque block to
mask an omitted entity.
The sparse case traced 16,384 samples, skipped 216 empty sections and 61
subcells, and checked 70 cells. DDA index construction peaked at 66,336 bytes
for that case and 58,040 for each of the other two admitted scenes.

### Independent parity and limits

The separate 54×48 mixed-material fixture used elevations of 23° and yaw angles
17°, 137° and 248°. Raw differing pixel counts were 0, 0 and 1 of 2,592 each.
Coverage matched in every view. At 248°, pixel (20,33) had absolute RGBA
deltas (10,4,19,0). The CPU average-depth sort reversed the per-ray order
there. The independent solver agreed with DDA. The three exception counts
for that view were 1 ordering, 0 diagonal and 0 projection rounding, union 1.
Separate controlled cases exercise all three mechanisms. The texture check
matches per-sample face identity with nearest and linear filtering at ss2.

For the private comparison, replace `--synthetic` with
`--input <city.litematic> --jar <client.jar> --force-limits --threads 12 --size 1024`,
then repeat at 2048 after recording both input hashes. Report rejection
separately. A run with omitted block-entity data cannot establish full-scene
parity. These measurements do not justify GPU work or a new default.

## Rendering optimization, 2026-12-28

The [optimization report](/performance-2026-12-28) documents CPU rasterization and GPU geometry reuse experiments, including baseline controls, implementation decisions, output validation, and measurement limitations.

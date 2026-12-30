---
title: "Rendering optimization: 2026-12-28"
description: "CPU rasterization and paged interaction: optimization methods, controlled measurements, and limitations."
---

This report records the rendering experiments of 28 December 2026, including the baseline established the previous evening. The goals were faster 4K CPU exports and lower upload traffic and frame times for full-detail paged scenes. Sampling, exact depth, transparency order, and resource budgets remained fixed. LOD and omitted entity details were not substitutes for optimization.

The experiments covered fixed costs and benefit bounds, CPU rasterization, and GPU geometry reuse. Each stage used its own frozen builds. Multiplying their improvements, or comparing the earliest and latest single observations, would not establish a cumulative speedup.

## 1. Conditions and baselines

The initial ledger identifies a Windows host with a Ryzen 5 5500 and GTX 1650 SUPER. Builds used Rust 1.100.1 MSVC, release, thin LTO, one codegen unit, and GPU support. Assets came from `26.2-Fabric.jar`. Private inputs and raw artifacts remain local.

| Workload | Fixed configuration | Timing boundary |
| --- | --- | --- |
| CPU image | `000001`, 4096 × 4096, SS1, 12 threads, explicit CPU, streamed meshing | Process wall time, including startup, preparation, PNG output, and exit |
| Paged interaction | Full 211³ scene, 2,744 pages, 1280 × 720, SS1, fixed 60-frame path with two reversals | CPU submission through GPU completion per frame; excludes preparation and captures |
| Fully resident control | `vss`, 4,894 pages, 1280 × 720, SS1; 120 samples for full runs | Same frame boundary; geometry uploads must remain zero |
| Cropped and synthetic controls | Size, budget, and repeat count stated for each stage | Compare only matching inputs, sample counts, and settings |

The full paged scene had an effective geometry budget of 1,446,627,453 B. A requested limit is not the effective limit. Preparing all pages in RAM does not make them GPU-resident. After shared geometry was introduced, logical resident-page counts also ceased to describe all geometry physically stored on the GPU.

B0 froze `d152bb4cc6069b6e7a399d1c6aab61de6f4d3291` plus a local patch. A warm-up preceded three alternating A/A pairs. The largest paired CPU 4K difference was 7.798%; paged frame p50 and p95 differences were 10.363% and 10.927%. These describe variation in that window, not confidence intervals or significance thresholds for later stages.

Later stages generally alternated frozen before/after builds on smaller inputs, then ran each full-scene build once. This report distinguishes contemporaneous comparisons from archived comparisons, where the old build was not rerun in the same window. GPU timestamps were diagnostic; formal frame timings normally disabled them. See [Measuring frame time](/performance-interactive) for field definitions.

## 2. Fixed costs and benefit bounds: B0 to V1

### Hypotheses, evidence, and decisions

The first candidates targeted avoidable adapter probing on cold starts and whether a high depth-rejection count justified rejecting whole blocks of raster work. Extra timing and upload accounting helped locate costs before choosing an implementation.

| Experiment | Evidence | Decision |
| --- | --- | --- |
| Cold Auto adapter probe, 384 square `vss`, 12 threads | Five original A/B pairs improved by a median 14.958%, 5/5 in the same direction. A same-code forced-probe control independently improved by a median 13.550%, 5/5. PNG and CPU backend were unchanged. | Keep the early CPU decision only for cold single-view jobs with at least eight resolved threads. Multi-view, warm, explicit-backend and low-thread behavior is unchanged. |
| Auto 32-page estimate omission | `stream_render_bounds` succeeds with zero allowed pages while the estimate returns `PAGE_LIMIT_EXCEEDED`; renderer allocation precedes streamed page building. Commit `0c07329` previously restored this preflight. | Keep sampling. Error timing and page-limit semantics are not equivalent without it. |
| Translucent resolve attribution | Four final timed 4K runs had resolve 4.160-4.982 s, bucket rendering 3.247-3.773 s, temporary-directory cleanup 0.224-0.249 s and writer join below 0.00015 s. No run reached the fixed 8 s slow-sample threshold. | Keep opt-in detailed timings. Do not implement a resident reader or spill-file rewrite without a reproduced slow sample; long-wait acceptance remains open. |
| Pixel rejection census | 2,484,112,230 tested samples reconcile into 2,295,661,300 depth rejects, 12,331,763 texture/edge rejects and 176,119,167 writes. PNG/statistics equal baseline. | Keep opt-in local counters; default rendering compiles out the additional reject accounting. |
| Conservative 8x8 depth culling | An intentionally optimistic whole-subtile upper bound found only 5,786 of 1,403,170,917 ordinary-opaque samples (about 0.000412%). This overestimates safe coverage. | Skip the real hierarchy and remove the probe. Raw depth rejection does not justify its maintenance cost. |

The GPU layout screen also found that an 80 B shared-offset record could reconstruct the original records exactly. Same-page expansion reached only 6.66 GiB/s, insufficient evidence of a complete-frame gain. A short-reload retention experiment increased reloads from 1,766 to 1,782 and worsened frame time. It was reverted. Diagnostics remained; the compression and retention candidates did not.

### Stage acceptance

V1 and B0 ran three final pairs each. This table retains the ledger's improvement definition, `(A−B)/A`: positive means less time, negative means more.

| Workload | Median (A-B)/A | Output equivalence |
| --- | ---: | --- |
| 4K explicit CPU | -1.278% (within noise) | PNG `150e2e77…`, statistics, backend identical |
| Auto `vss` 384, 12 threads | +16.005% (range 10.002%-17.150%) | PNG, statistics, backend identical; peak working set 706,154,496 -> 640,966,656 B |
| Dense GPU `000001` process time | -1.768% (within noise) | Upload P50/P95 `1016262196/1195507024 B`, budget, zero missing pages, all non-timing fields identical |
| `vss` GPU process time | +0.498% (within noise) | Zero upload, budget, zero missing pages, all non-timing fields identical |

V1 established only the cold Auto gain. CPU 4K time, long translucent-resolve waits, and paged interaction had not met their targets. That verdict applies to this stage, not to the different approaches evaluated later.

## 3. CPU rasterization and paged geometry: R1 to R3

### R1: Tighter scan bounds and fewer unnecessary uploads

The CPU retained half-pixel centers and the then-current closed-edge rules while tightening safe triangle scan bounds and testing short spans directly. Translucent triangles now use the [top-left rule](rendering.md#cpu-visibility-and-transparency). Row-depth speculation did not have a stable benefit and was dropped. The GPU reused the current frame's 8 × 8 depth tiles and used conservative geometry sub-bounds to avoid uploads only where invisibility could be established.

### R2: Depth lower bounds and incremental tile updates

The CPU used outward-biased row endpoints and a plane-depth lower bound. Equal-depth and boundary cases retained per-sample tests. The GPU refreshed only depth tiles that the preceding draw batch could have changed, preserving page selection order. One-way scans, per-edge correction, finer geometry bounds, and 4 × 4 depth tiles were discarded because of directional regressions or insufficient complete-frame benefit.

### R3: Move repeated work out of inner loops

The CPU prefiltered model backfaces per view, reused vertex and AO templates, and binned during projection. Work proved occluded could skip shading, translucent spill writes, or sorting while preserving logical coverage counts. Depth ties and borderline edges retained the original decisions.

The GPU used shared attributes within the existing transfer window and read them in the vertex shader. This reduced repeated attributes without expanding the window or reordering transparency. Full records remained the fallback for a full table, unsuitable attributes, or too little window space.

### Full-scene observations

Each row is the new build at that stage, not a contemporaneous time series. R1's preceding CPU observation was the median of three archived V1 runs. Each new full-scene build in R1–R3 ran once.

| Stage | CPU 4K process time | Paged frame p50 | Paged frame p95 | Geometry uploads p50 |
| --- | ---: | ---: | ---: | ---: |
| R1 | 20.080 s | 195.899 ms | 258.184 ms | 921,499,564 B |
| R2 | 19.563 s | 228.888 ms | 274.061 ms | 921,499,564 B |
| R3 | 12.107 s | 107.670 ms | 121.352 ms | 468,131,272 B |

R2's full-scene frame time was higher than R1's. Smaller-input improvements do not replace that observation. R3's preceding CPU build took 19.563 s; alternating cropped controls also showed gains, but the single full-scene run does not establish a general percentage. Prepared host geometry fell from 8,869,212,584 B to 4,660,341,816 B in R3. That is geometry storage, not peak VRAM.

## 4. GPU path: Submission, repeated transfers, and tail latency

### R4: Reuse fully resident draw plans

With no geometry uploads in `vss`, per-page command encoding was the next cost. Both layers reused plans keyed by visible pages and face groups. Native indexed multi-draw and indirect first-instance support enabled batched submission when the budget allowed it. Missing pages, insufficient budget, or unsupported devices retained the earlier path.

The full 120-frame comparison changed p50 from 11.495 ms to 4.025 ms and p95 from 14.655 ms to 5.366 ms. Five alternating 24-frame pairs improved both percentiles. The gain depended on draw count and residency: the 80³, 64 MiB paging control had flat p50 and 4.62% higher p95. Merging layer submissions, changing texture wrapping, and corner lookup experiments lacked consistent gains and were reverted.

### R5: Reuse face ranges and shorten full preparation

Many ranges uploaded in one frame were needed again in the next. Immutable face ranges could remain in spare main-cache budget and be drawn using current visibility and original order. Complete page allocations took priority. Bulk preparation built and encoded pages in parallel, then assigned dictionary IDs serially in page order.

Retaining ranges for two absent frames reduced some reversal traffic but did not consistently improve complete frames, so it was discarded. R5's median improved in the contemporaneous comparison, but p95 worsened. Fewer transferred bytes had not solved slow frames.

### R6: Dictionary capacity and reversal reloads

A 16-bit attribute bank could fill at 65,536 rows. A second bank used the existing window while retaining draw order. Fully encoded, indexable fallback geometry used the compact physical stride without changing logical charges or admission order. Existing face ranges could survive arena growth, and completed depth readback retired preceding uploads without another wait.

### R7: Reuse GPU ranges and reduce depth readback

Page promotion reused existing ranges and filled newly exposed directions before drawing. Actual physical capacity governed growth and reclamation. An idle transfer window reduced 8 × 8 depth tiles, retaining the CPU fallback. Unlike the earlier standalone readback experiment, this stage also changed geometry reuse and submission. The combined gain cannot be attributed to depth reduction alone.

### R8: Filter geometry against rasterized occluders

Dense overviews first rasterized actual opaque occluders, then filtered pages and quads. Cutouts could not establish coverage. Surviving geometry retained its original order. Depth snapshots were collected together, and spare space could prefetch faces needed after a turn. Median frames improved substantially, but reversal-time cache uploads kept p95 above the 20 ms target.

### R9: Shared complete geometry and exact overflow lookup

When the prepared scene fit, the GPU stored eight bytes per quad plus shared attributes for both layers and all directions. Rotation changed the draw list rather than replacing geometry. Visible records expanded in their original order. Insufficient budgets retained streamed rendering.

The first candidate still fell back on the full scene. Smaller stress inputs showed that probing could fail before the coordinate table was actually full. An exact secondary lookup handled collisions without rejecting the whole store. True capacity exhaustion and low-budget controls continued to exercise the fallback.

### Full-scene comparisons

Every entry is one 60-frame run per build, reporting end-to-end frame percentiles. R7–R9 use preceding archived results, not fresh paired observations in the same window.

| Stage and comparison | p50: before → after | p95: before → after | Limitation |
| --- | ---: | ---: | --- |
| R5, contemporaneous builds | 132.219 → 84.320 ms | 158.559 → 167.124 ms | Worse p95 and higher peak working set |
| R6, contemporaneous builds | 89.869 → 78.732 ms | 186.186 → 125.233 ms | Longer preparation; fully resident crop did not improve |
| R7, archived preceding result | 78.732 → 58.639 ms | 125.233 → 69.016 ms | Higher p95 in the resident 80³ control and higher process peak memory |
| R8, archived preceding result | 58.639 → 17.870 ms | 69.016 → 55.526 ms | Missed 20 ms p95; higher upload p95 |
| R9, archived preceding result | 17.870 → 15.420 ms | 55.526 → 18.533 ms | Met this path's target at the cost of longer preparation |

R9 geometry upload p95 fell from 49,025,680 B to zero, but preparation rose from 26.924 s to 37.049 s. The process including capture took 35.097 s before and 42.960 s after. Zero uploads describes sampled geometry traffic, not initialization or command buffers. This improves prepared interaction, not necessarily loading or the first image.

Capture checks covered the full-scene endpoint and smaller budgets, turns, axis crossings, zoom, transparency, and multiple banks. Full-scene comparisons saved the final PNG, not hashes of every trajectory frame. See [Residency frame-time experiments](/residency-framerate-results) for detailed measurements.

## 5. Correctness and check records

These results come from logs saved at each stage. The documentation revision did not rerun them. Test sets overlap across stages and must not be summed as independent coverage.

| Stage | Output checks | Checks recorded at that stage |
| --- | --- | --- |
| V1 | Four real views matched byte for byte | 1,879 passed, 27 ignored, 1 filtered after excluding a `cost_attribution_baseline` failure reproduced on the unchanged baseline. An existing blank line also blocked formatting; this was not a clean full quality gate |
| R1 / R2 / R3 | 32 / 68 / 36 small-scene or crop pairs respectively, plus full-scene captures | 355 / 384 / 587 focused tests passed respectively |
| R4 / R5 / R6 | 26 / 32 / 28 PNG pairs respectively | 230 / 233 / 236 focused GPU tests passed respectively |
| R7 / R8 | 36 / 32 additional capture pairs respectively | 237 / 241 focused GPU tests passed respectively |
| R9 corrected build | 20 additional PNG pairs; full-scene endpoint matched the archived image | 167 GPU unit and 78 integration tests passed; 10 existing ignored tests. Scoped formatting and Clippy passed |

## 6. Evidence index and reproduction limits

The paths below are ignored local artifacts under the repository root, not public download links. They hold frozen binaries, hashes, commands, individual timings, or check logs. Private schematics and client assets are not published. The public report supports review of methods and conclusions but is insufficient to replay the original scenes independently.

| Stage | Local artifact directory or file |
| --- | --- |
| B0 | `out/perf-b0-d152bb4-20261227-222132/ledger.md` |
| Fixed costs and rejected candidates | `out/perf-c1-20261227-231259/`, `out/perf-c3-20261228-000925/`, `out/perf-c4-20261228-003621/`, `out/perf-a1-20261228-001617/` |
| Initial GPU screen | `out/perf-g1-20261227-233535/`, `out/perf-g2-20261227-234512/`, `out/perf-g4-20261227-235916/` |
| V1 | `out/perf-v1-20261228-004642/ledger.md` |
| R1 / R2 / R3 | `out/perf-raster-20261228-015417/`, `out/perf-next-20261228-024246/`, `out/perf-arch-20261228-033848/` |
| R4 / R5 / R6 | `out/perf-resident-20261228-121211/`, `out/perf-full-20261228-133722/`, `out/perf-tail-20261228-141714/` |
| R7 / R8 / R9 | `out/perf-80-20261228-152005/`, `out/perf-20-20261228-162424/`, `out/vram-20261228-184050/` |

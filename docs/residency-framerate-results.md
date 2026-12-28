# Residency frame-time experiments

Measurement periods: 2026-12-06 and 2026-12-27/28.
Host: Windows 11, Ryzen 5 5500, GTX 1650 SUPER.
Scope: complete textured frames for `test-No2/vss.litematic` and `000001`.
Spec: `tasks/residency-framerate-spec.md`.

This report records historical implementation comparisons, including rejected
experiments. Unless a section gives a later date, its baseline is the initial
2026-12-06 experiment. Each section defines its own comparison: “current,”
“new,” “previous” and “final” identify that experiment's builds, not the current
release or a single baseline shared by every table. The report does not record
source revisions or binary hashes for those builds.

Frame times include GPU completion unless explicitly identified as window
presentation-call intervals. GPU queue timestamps and CPU stage intervals are
reported separately. PNG equality applies to the captured views, not every
frame of an orbit.

## Method

The measured `residency_profile` example prepared all geometry in RAM, settled
initial resident-page growth, warmed five frames and sampled a fixed orbit:
`yaw = 45 + 2 * (sample_index % 24)`, elevation 30, sphere fit, 1280x720,
supersample one. Every sample submitted a complete frame and waited for GPU
completion. Frame intervals excluded parsing, initial meshing and image exports.
The method required zero missing pages and included overflow uploads in frame time.

GPU timing was opt-in because it waited for query results. Marker intervals
covered the GPU queue timeline, including starvation between draws and
synchronization inside overflow processing. They were not sums of active
shader execution time and cannot be substituted for wall-clock frame times.
Timing-disabled runs supplied the optimization comparisons. Window presentation
retained its asynchronous default in the evaluated renderer.

The command below records the original local benchmark invocation and
comparison flags. Reproducing a particular table requires its measured source
variant, release profile and private inputs; the invocation alone does not
identify a historical binary.

```powershell
cargo run --release --config 'profile.release.lto=false' --config 'profile.release.codegen-units=16' -p blockscope-cli --features gpu --example residency_profile -- fixtures/private/test-No2/vss.litematic fixtures/private/texture/26.2-Fabric.jar 120 0
# Set BLOCKSCOPE_DIRECT_DRAWS=1 for direct command encoding.
# Set BLOCKSCOPE_BUFFERED_UPLOADS=1 for intermediate copies without retained ranges.
# Set BLOCKSCOPE_PROFILE_ZOOM=2 for a cropped camera comparison.
# Use timing=1 (the fourth argument) for GPU queue/CPU stage attribution.
# Substitute fixtures/private/000001.litematic for the stress scene.
```

The initial measurements used an independent temporary manifest targeting that
exact example and `opt-level=3`, matching the local viewer's release profile.
The workspace release profile also enabled LTO; both variants in a comparison
must use the same profile. No other viewer was running during the initial
experiments. Later sections state their own run conditions where recorded.

## Attribution before optimization

| Scene | Frame p50 / p95 | Resident opaque CPU submission p50 | Opaque overflow CPU interval p50 | GPU opaque / translucent queue p50 | Geometry uploads p50 |
| --- | --- | --- | --- | --- | --- |
| vss, 120 timed samples | 16.924 / 19.517 ms | 9.637 ms | 0 | 13.776 / 0.989 ms | 0 |
| 000001, 60 timed samples | 351.993 / 457.609 ms | 1.451 ms | 273.031 ms | 275.208 / 59.754 ms | 1,060,599,604 bytes |

`vss` has all 4,894 pages resident and draws 1,695,924 quads at the last camera.
`000001` has 223 of 2,744 wanted pages resident at that camera and 8.09 GiB of
prepared RAM geometry. Its opaque overflow interval includes host copies,
uploads, depth probes, drawing and internal GPU waits. Increasing worker meshing
parallelism cannot remove this steady-state cost.

## Compact opaque command reuse

The evaluated optimization cached one render bundle with the exact ordered
compact draw ranges, arena buffer, origin bindings and atlas binding. Camera
uniforms continued to update; changed visible ranges or bindings invalidated
commands. Cache uploads released old command/resource references before arena
growth. A plan had to match twice before bundle construction, avoiding
compilation during continual cache churn. Translucent draw order stayed
identical. The cache used wgpu's
[reusable render bundles](https://docs.rs/wgpu/30.0.2/wgpu/struct.RenderBundle.html).

Alternating independent processes, 120 samples each, GPU timing disabled:

| Run | Direct p50 / p95 | Bundle p50 / p95 |
| --- | --- | --- |
| 1 | 16.147 / 18.764 ms | 13.670 / 18.327 ms |
| 2 | 16.063 / 18.595 ms | 13.211 / 16.906 ms |

The median reduction was 15.3-17.8%, exceeding the direct-run variation. All runs
had zero missing pages/uploads and identical final geometry counts. This was a
GPU-completion benchmark, not display refresh or input-to-photon latency.

The cropped `zoom=2` camera also improved under the same alternating
120-sample method:

| Run | Direct p50 / p95 | Bundle p50 / p95 |
| --- | --- | --- |
| 1 | 22.138 / 26.952 ms | 18.373 / 22.013 ms |
| 2 | 21.743 / 24.402 ms | 18.245 / 21.963 ms |

Median reductions are 17.0% and 16.1%. Both variants still have all 4,894 pages
resident, zero uploads/missing pages and 1,695,924 final quads. Zoom increases
pixel work even though this fixture's conservative drawable-page set is the same.

Separate image-only runs at zoom two/yaw 45 export byte-identical PNGs through
direct draws and bundles: SHA-256
`C79E0F9B9E366942C2B16A9801F8BB6494177EFE04C9EF91790D959517EE8233`.
Their timings are not included in the performance tables.

The rebuilt local viewer, `vss --zoom 2 --benchmark 120`, reported GPU-surface
presentation-call intervals of 15.049 / 18.795 ms p50/p95, with the same complete
resident set and zero uploads. Stage medians: acquisition 50 us, render submission
14,501 us, blit/presentation 407 us. These intervals omit explicit GPU-completion
waiting and physical scanout; compare them separately from the tables above.

## Complete resident frames (2026-12-28)

The candidate evaluated in this section reused both layers when visible pages
and face groups stayed the same. On devices with native indexed multi-draw
and indirect first instance support, it could batch those draws without
reordering pages, depth ties or translucent fragments. It retained the previous
path when pages were missing, the command list would exceed the budget or the
device lacked support. `BLOCKSCOPE_DIRECT_DRAWS=1` disabled both forms of
command reuse.

Compared with the section's preceding-release build (not the older direct-draw
baseline above), the same 120-frame `vss` orbit measured 11.495 → 4.025 ms p50 and
14.655 → 5.366 ms p95, including GPU completion. Both runs had 4,894 resident
pages, no missing pages, zero median and p95 geometry uploads, and identical
final PNG bytes. Five alternating 24-frame pairs improved in both percentiles.
The gain depends on draw count: a denser 125-page resident crop improved by
28.5% at p50, while the same crop under a 64 MiB paging budget had flat p50
and 4.6% higher p95. Combining both layers into one submission, changing atlas
wrapping, scalar dictionary reads and a packed corner lookup did not
consistently improve complete frames and were discarded.

## Fully loaded `000001` (2026-12-28)

All 2,744 pages were prepared in RAM, not all in VRAM. The same 4,096 MiB
request was clamped to 1,446,627,453 bytes for page geometry in both releases.
The final frame had 225 resident pages and 17,823,469 quads. Overflow was
included in every timed frame; no pages were missing. The final PNG matched
both the preceding release and the historical capture byte for byte
(SHA-256 `1b04b116a9666eecd0eafbba0f133a8d0f3880192d93270be56810b3cd20085d`).

One serial pair of release runs, same 60-frame orbit, GPU timing off:

| Metric | Preceding release | Current |
| --- | ---: | ---: |
| Prepare all RAM geometry | 39.513 s | 24.734 s |
| Complete frame p50 | 132.219 ms | 84.320 ms |
| Complete frame p95 | 158.559 ms | 167.124 ms |
| Geometry uploads p50 | 468,131,272 B | 64,153,980 B |
| Whole process including startup and PNG | 57.179 s | 39.336 s |
| Peak process working set | 5,629.61 MiB | 5,802.98 MiB |

The evaluated bulk preparation built pages in parallel and assigned dictionary
IDs in source order. Streaming could retain immutable face ranges in unused
page budget. The active view still determined visibility and draw order, and
complete page allocations took priority. Keeping ranges for an additional
absent frame reduced some reversal uploads but did not consistently improve
frame times; that variant was discarded.

The full scene improved at the median, **not at p95**. The same-day control
was slower than the historical run. Five alternating 24-frame pairs on a
112³ crop at 144 MiB reduced median p50 from 28.484 to 17.700 ms and p95
from 32.297 to 20.425 ms. A fully GPU-resident 80³ control did not benefit
from range retention (three 120-frame pairs, p50 6.129 → 6.232 ms).

## `000001` camera reversals (2026-12-28)

This section compared a frozen preceding-release binary with the candidate.
Each ran once, sequentially on the same GPU, using the full 211³ scene,
1280×720 SS1, 60 timed frames including both reversals, GPU timestamps off
and a GPU completion wait
per frame. Both runs prepared 2,744 pages, ended with 225 resident pages and
17,823,469 quads, and had no missing pages. The effective page budget stayed
at 1,446,627,453 B. The last PNG matched the historical SHA-256 above.

| Metric | Frozen release | Current | Change |
| --- | ---: | ---: | ---: |
| Complete frame p95 | 186.186 ms | 125.233 ms | -32.74% |
| Complete frame p50 | 89.869 ms | 78.732 ms | -12.39% |
| Geometry uploads p95 | 322,804,056 B | 180,529,720 B | -44.07% |
| Prepared geometry | 4,660,341,816 B | 3,592,171,568 B | -22.92% |
| Peak process working set | 5,681.58 MiB | 4,420.37 MiB | -22.20% |
| Prepare all RAM geometry | 24.750 s | 26.295 s | +6.24% |
| Process including startup and PNG | 40.331 s | 38.356 s | -4.90% |

The shared GPU's load varied. The reduction relative to the **earlier**
167.124 ms p95 was 25.07%, not 30%. The same-run pair measures this orbit,
not a stable guarantee across scenes. Three alternating pairs per smaller
control gave median p95 changes of 57.857 → 41.243 ms (147³, 640 MiB),
71.787 → 65.797 ms (163³, 800 MiB), and 7.799 → 8.061 ms (fully resident
80³, no uploads). The 4,894-page `vss` sweep also retained zero uploads.

- The original table could fill after 65,536 distinct rows. A second bank
  used capacity from the existing streaming window when space permitted.
  Contiguous draws bound the correct bank without changing vertex math or
  reordering layers. A sparse stress fixture used 117,973 rows; its p95 upload
  dropped from 77,864,768 to 6,260,544 B. Exhausting both banks still selected
  the original records for the whole layer.
- When all fallback layers were known to be indexed before drawing started,
  their physical buffers used the indexed stride. Logical charges, admission
  order and eviction remained unchanged. Spare space could hold idle face
  ranges until allocation pressure, including across arena growth when copies
  fit.
- Partial selections could issue indexed multi-draw without retaining stale
  commands. A completed depth readback also retired preceding staging writes.
  Per-vertex bank decoding and grouping adjacent queue writes did not show
  consistent additional frame-time gains and were discarded.

All 28 pairs of PNG captures matched byte for byte (22 distinct outputs),
including direct draws, multi-bank rendering, low budgets, zoom and axis
crossings. This compares the captured views, not every frame of the orbit.

## `000001` under 80 ms at p95 (2026-12-28)

The uncropped 211³ scene measured **69.016 ms at p95**, 10.984 ms below the
target in this experiment. This section compares one candidate 60-frame run
with the recorded camera-reversal run above. Both used the same 720p SS1
orbit, including both reversals, with wall-clock timing through GPU completion.
Neither capture time nor scene
preparation is part of frame latency. This is not a worst-case bound.

| Metric | Previous | New | Change |
| --- | ---: | ---: | ---: |
| Complete frame p50 | 78.732 ms | 58.639 ms | -25.52% |
| Complete frame p95 | 125.233 ms | 69.016 ms | -44.89% |
| Opaque overflow p95 | 97.289 ms | 54.445 ms | -44.04% |
| Translucent pass p95 | 14.938 ms | 4.050 ms | -72.89% |
| Upload p95 | 180,529,720 B | 21,927,640 B | -87.85% |
| Peak process working set | 4,420.37 MiB | 4,636.29 MiB | +4.88% |

All 2,744 pages were prepared in RAM (3,592,171,568 B). The effective budget
was unchanged at 1,446,627,453 B. Both final frames had 225 GPU-resident
pages, zero missing pages and 17,823,469 visible quads. Their PNGs matched
byte for byte, SHA-256
`1b04b116a9666eecd0eafbba0f133a8d0f3880192d93270be56810b3cd20085d`.
The sampled GPU memory peaks were 1,383.69 and 1,312.62 MiB respectively;
the previous monitor missed the final poll, so this is not evidence of
lower peak VRAM use. Preparation took 26.295 and 26.765 s respectively.

The candidate allowed a promoted page to reuse GPU face ranges on a camera
turn rather than uploading the entire page. It filled newly exposed faces
before drawing and used actual buffer capacities for growth decisions without
changing page admission. Adjacent draws shared passes in their original order.
Depth probes reduced the same 8×8 tile maxima in the idle transfer window,
reading back 57,600 B rather than 3,686,400 B at 720p. The original CPU
reduction remained the fallback. The timing above measured these changes
together, not the effect of depth reduction alone.

Three alternating pairs per control gave the following median frame p95s:

| Control | Frames per run | Previous | New |
| --- | ---: | ---: | ---: |
| 80³, fully GPU-resident, zero uploads | 72 | 7.723 ms | 8.750 ms |
| 147³ | 50 | 42.630 ms | 24.887 ms |
| 163³ | 50 | 51.685 ms | 28.361 ms |
| 179³ | 60 | 67.324 ms | 59.947 ms |

The fully resident control was slower. These results apply to the measured
workloads, not all scene sizes. All 36 additional capture pairs (21 distinct
images) matched byte for byte, including zoom, axis crossings, low budgets,
multiple banks, transparent layers and direct draws. Only the final PNG
of each run was compared, not every frame of the trajectory.

## `000001` 20 ms p95 attempt (2026-12-28)

The candidate's median was below 20 ms; its p95 was not. This comparison used
one new run of the uncropped scene against the archived 69.016 ms result above.
Both used the same 1280×720 SS1 orbit,
60 measured frames, per-frame GPU completion, 4,096 MiB requested and
1,446,627,453 B effective page budget. No tracing, timestamp sampling or
diagnostic overrides in the full run. Both prepared all 2,744 pages in RAM,
ended with 225 GPU-resident pages, and reported zero missing pages.

| Metric | Previous | New |
| --- | ---: | ---: |
| Complete frame p50 | 58.639 ms | 17.870 ms |
| Complete frame p95 | 69.016 ms | 55.526 ms |
| Opaque overflow interval p50 / p95 | 45.599 / 54.445 ms | 9.022 / 33.142 ms |
| Cache upload interval p95 | 3.749 ms | 22.798 ms |
| Geometry uploaded p50 / p95 | 5,473,464 / 21,927,640 B | 11,765,960 / 49,025,680 B |
| Preparation | 26.765 s | 26.924 s |
| Whole process including capture | 37.781 s | 35.097 s |
| Peak working set | 4,636.29 MiB | 4,388.77 MiB |

Frame p50 fell 69.53% and p95 fell 19.55%. The p95 gap is still 35.526 ms.
Cache uploads alone exceeded the target at p95. These intervals include
host work and waits, not isolated GPU execution; percentile values cannot
be added or attributed to a particular frame. The dedicated GPU counter
sampled 1,312.62 and 1,260.05 MiB respectively, but missed the new process
on its last poll. Do not infer a VRAM saving.

In this candidate, dense overview frames used rasterized opaque surfaces to
reject hidden geometry before upload or drawing. Cutouts did not supply
coverage. Surviving records retained their original order, including for glass.
Depth snapshots for admission were collected together. The original probes
handled grid-aligned views and insufficient coverage. On turns, spare space
could hold opposing faces in advance, trading extra transfers for fewer cold
misses.
The final page-filtered count changed from 17,823,469 to 16,268,242 quads;
it is not a GPU survivor counter. The final PNG is byte-identical:
`1b04b116a9666eecd0eafbba0f133a8d0f3880192d93270be56810b3cd20085d`.

Median p95 of three alternating pairs per control:

| Control | Measured frames | Previous | New |
| --- | ---: | ---: | ---: |
| 80³, fully resident | 72 | 7.921 ms | 7.191 ms |
| 147³ | 50 | 24.596 ms | 12.176 ms |
| 163³ | 50 | 29.156 ms | 16.000 ms |
| 179³ | 60 | 55.714 ms | 27.863 ms |

New 179³ p95 ranged from 14.493 to 28.638 ms. The single zoom and tight-budget
checks were slower at p95 (17.147 → 23.991 and 15.293 → 18.266 ms). All
32 additional PNG pairs matched byte for byte and by SHA-256, with matching
final resident counts, including axis crossings, multiple banks, cutouts,
glass and camera reversals. These are endpoint captures, not hashes of each
frame. Measurements and checksums: `out/perf-20-20261228-162424/` (local).

## Dense scenes with shared GPU geometry (2026-12-28)

The shared-geometry candidate's full `000001` orbit measured **18.533 ms p95**,
66.62% below the preceding 55.526 ms and 1.467 ms under the 20 ms target.
Both figures are single 60-frame runs on the GTX 1650 SUPER, 1280×720, SS1,
same camera path, same
1,446,627,453 B effective page budget, waiting for GPU completion every frame.
They measure warmed interaction, not loading time or display latency.

| Metric | Previous | Shared geometry |
| --- | ---: | ---: |
| Complete frame p50 / p95 | 17.870 / 55.526 ms | 15.420 / 18.533 ms |
| Geometry uploads p50 / p95 | 11,765,960 / 49,025,680 B | 0 / 0 B |
| Cache upload interval p95 | 22.798 ms | 0.032 ms |
| Opaque overflow interval p95 | 33.142 ms | 12.698 ms |
| Preparation | 26.924 s | 37.049 s |
| Whole process including capture | 35.097 s | 42.960 s |
| Peak process working set | 4,388.77 MiB | 3,945.31 MiB |

When the prepared scene fit this candidate's store, the GPU held both layers
and all face directions in eight bytes per quad plus shared attributes.
Camera turns changed the draw list instead of replacing geometry. Visible
quads expanded in their original order before shading. Upload counts excluded
commands and initial preparation. The measured trade-off was **10.125 s more preparation**.
Dedicated GPU memory samples rose from 1,260.05 to 1,429.30 MiB; both final
polls missed the process. This is not a measured VRAM saving.

The first candidate fell back to streaming at 28.004 ms p95. Two smaller
two-bank scenes reproduced that fallback with 29 and 67 colliding styles.
The corrected candidate used an exact secondary lookup instead of
invalidating the entire store. Both scenes went from over 7 MB of geometry
uploads at p95 to zero. A 4 MiB staging limit and a 179³ scene at 640 MiB
still selected streaming.

Both full runs prepared 2,744 pages (3,592,171,568 B of host geometry),
ended with 225 logical cache admissions, 16,268,242 candidate quads and no
missing pages. Logical admissions no longer count all physically stored
pages. The final PNG matched byte for byte, SHA-256
`1b04b116a9666eecd0eafbba0f133a8d0f3880192d93270be56810b3cd20085d`.
Twenty additional endpoint comparisons on the corrected build also matched,
including turns, zoom, glass, cutouts, dictionary pressure and low budgets.
These are not hashes of every frame. Local measurements:
`out/vram-20261228-184050/full/gpuDenseShot-C-0.record.json`.

## Earlier standalone depth reduction (discarded)

An experiment reduced each 8x8 depth tile on the GPU and read back only its
maximum, shrinking the 720p payload from 3,686,400 to 57,600 bytes per probe.
Tests covered clear holes, partial edge tiles and repeated mapping. The real
stress-scene PNG stayed byte-identical (SHA-256
`0CAFA8AF4B300D21D5CBF5FC125A90F90F4F59D4A30E8DFAD1AE9CC608DCF050`).

Alternating independent `000001` processes, 60 samples each, timing disabled:

| Run | CPU reduction p50 / p95 | GPU reduction p50 / p95 |
| --- | --- | --- |
| 1 | 326.035 / 365.459 ms | 334.014 / 427.196 ms |
| 2 | 325.158 / 364.696 ms | 331.593 / 367.174 ms |

All four runs drew 20,149,455 quads at the final camera, retained 223 pages and
uploaded a median 1,060,599,604 bytes per frame. Both modes reserved the same
115,200 bytes for the probe buffers, avoiding an admission-budget difference.
The smaller payload did not improve complete-frame time. The GPU reduction,
its API, shader, buffers and experiment-only tests were removed at that time.

An earlier 24-sample GPU reduction run overlapped a development build; its
408.130 ms median was excluded. The isolated 120-sample 313.934 ms run used a
different sample count/cache trajectory from that preliminary baseline and
does not establish an improvement. Only the paired rows above decide the result.

## Initial experiment decisions

| Experiment | Evidence | Verdict |
| --- | --- | --- |
| Reuse compact opaque commands | vss medians 16.063-16.147 to 13.211-13.670 ms; identical geometry | Keep |
| Reduce depth tiles on GPU before readback | 325.158-326.035 to 331.593-334.014 ms despite 64x smaller depth payload | Discarded |
| Assemble streamed records directly in wgpu staging | 338.786-363.353 to 196.963-207.031 ms; identical upload bytes, draw counts and PNGs | Keep |
| Expand quads through a shared six-index buffer | vss GPU frame 11.528 to 11.483 ms; wall median 13.223 to 13.068 ms across five pairs, with unstable p95; exact PNGs | Discarded: GPU gain within noise |

The direct staging implementation retained references to encoded record slices
until a transfer batch was full. It then wrote those slices directly into
`Queue::write_buffer_with`'s write-only view and dropped the view before
submitting the draw. This removed the intermediate byte-vector allocation/copy
without changing draw order, record format, transfer size or the four-window
staging backlog limit. The evaluated implementation retained the buffered path
for diagnostic comparisons. Staging-view lifetime and submission order followed the
[wgpu 30 queue contract](https://docs.rs/wgpu/30.0.2/wgpu/struct.Queue.html#method.write_buffer_with).

Alternating independent `000001` processes, 60 samples each, timing disabled
(execution order: staging 1, buffered 1, staging 2, buffered 2):

| Run | Buffered p50 / p95 | Direct staging p50 / p95 |
| --- | --- | --- |
| 1 | 363.353 / 401.998 ms | 207.031 / 257.051 ms |
| 2 | 338.786 / 399.694 ms | 196.963 / 254.741 ms |

The paired median reductions are 43.0% and 41.9%, exceeding run variation.
Every run reports zero missing pages, 223 resident / 2,744 wanted pages,
20,149,455 quads at the final camera and a median 1,060,599,604 uploaded bytes.
The second staging run and both buffered runs exported byte-identical PNGs:
SHA-256 `2922F58C6D6E613EDB1A1EC529553924B2F85AFD4CA321D36576F13081147613`.
The first staging run did not export a PNG; the synthetic regression covers
bitwise image equality at four cameras across both upload modes.

## Discarded indexed quad expansion

A shared `0,1,2,0,2,3` index buffer can express each quad with four vertices
instead of six non-indexed vertices. The compact and full-record shaders must
then use the index as the corner number directly; applying their existing
`0..5` corner remap to the six indices drops one triangle and fails image
parity. With that correction, both scenes exported byte-identical PNGs to the
non-indexed path.

The correct version did not produce a repeatable complete-frame win. Five
alternating `vss` pairs at 120-240 samples gave wall medians of 13.059-13.985 ms
non-indexed and 12.373-13.597 ms indexed (pair medians 13.223 and 13.068 ms),
while p95 ranged from 16.155 to 18.233 ms and from 15.776 to 25.783 ms
respectively. GPU queue timestamp attribution was effectively flat: opaque
10.347 to 10.267 ms and complete GPU frame 11.528 to 11.483 ms. Those queue
intervals were not active shader time. On `000001`,
one 20-sample pair improved 203.872 to 200.523 ms with the same 223 resident
pages, 19,089,760 quads and 1,096,394,040 uploaded bytes. That is not enough
evidence to retain the added index state and shader changes for this workload.
The experiment was reverted. Its measurements and PNGs were stored in a local
temporary session directory; this report does not record its path.

## Geometry-cost assessment after the initial experiments

Direct staging did not compress the scene or remove the host-to-device transfer:
the initial `000001` implementation still uploaded roughly 1 GiB per complete
frame. The assessment therefore identified transferred/submitted geometry,
rather than display presentation or background meshing, as the remaining
steady-state cost. The following were historical investigation criteria, not
current transfer totals or new development commitments. Later dated sections
report the subsequent geometry experiments.

- Share exact model geometry where actual duplicate rates justify it. The older
  state-instancing attempt increased GPU time by 6-9x and did not make textured
  `000001` fit, so reuse alone is not proof of faster drawing. Off-grid models
  need exact positions, UVs, per-instance lighting and neighbor-dependent shapes.
- Test conservative visibility at a smaller unit than the existing 16-block
  page. The measured full-wall graph found zero wall pages on this fixture;
  replacing its traversal alone would not address the observed traffic.
- Treat approximate distant representations as a separate fidelity decision.
  They are not part of the complete-detail measurements in this report.

## 2026-12-27/28 transfer and retention screening

A frozen A/A baseline used 60-sample `000001` and 120-sample `vss` runs.
Dense frame P50/P95 noise was 10.363%/10.927%, with identical per-process
upload percentiles. The effective dense budget was 1,446,627,453 B and every
frame had zero missing pages. `vss` had zero uploads after warmup.

Opt-in exact per-frame diagnostics reconcile every streamed and cache-promoted
vertex byte after face-group filtering, with aligned page-origin tables listed
separately. No geometry is copied for history. The main results were:

| Measurement | Result |
| --- | ---: |
| Legacy dense upload P50/P95 | 1,016,262,196 / 1,195,507,024 B |
| Stream/cache P50 (independently computed) | 975,036,380 / 61,973,620 B |
| Adjacent-frame repeated stream P50 | 915,698,308 B |
| Cache reloads over 60 frames | 1,766 |
| `vss` stream/cache/origin uploads | 0 |

Full fallback records dominate traffic. Real-record T4 checks found all
77,604,190 full records bit-exact under an 80 B page-shared-offset layout, while
only 56.163% qualified for 52 B grid positions and the 20 B compact constraints
failed. A new WGSL/Rust shared-offset mirror verified complete 92 B output, but
its best-case same-page expansion ran at only 6.66 GiB/s (150.23 ms/GiB).
Cross-page dispatch would be more complex. No layout entered a real-frame G3
experiment; byte savings alone do not establish a frame-time win.

A separate G4 experiment retained pages with repeated short reload intervals.
It changed the cache trajectory but increased total reloads from 1,766 to 1,782
and reload bytes from 3,423,683,516 to 3,453,840,104 B. The diagnostic pair's
frame P50/P95 changed from 233.556/330.098 to 251.149/343.652 ms, while upload
P50 decreased only about 0.39%. The candidate was reverted; this experiment
provided no basis for another hotness threshold.

These negative results did not meet the optimization objective. The evaluated
final build retained exact upload diagnostics, but not the rejected formats or
retention policy.

### Three-pair comparison (B0 vs screening-final binary)

Dense `000001` upload P50/P95 stayed `1016262196/1195507024 B` in every run and
`vss` stayed at zero; budgets and zero missing pages are unchanged. Dense frame
P50/P95 ranges were A 223,980-258,832 / 290,386-327,348 us and B 249,699-269,432
/ 311,345-340,588 us; `vss` A 12,478-12,980 / 14,862-17,503 us and B
12,510-13,499 / 15,222-21,983 us. The ranges overlapped, and the A/A comparison
showed substantial variability. These limited repeats did not establish a
stable improvement or rule out a regression. Four captured viewpoints were
byte-identical between the binaries.

## Recorded initial verification

The following verification record belongs to the initial optimization builds;
it is not a test result for every later candidate in this report.

Focused GPU regression tests passed for timing enable/disable, repeated complete
images, compact command reuse across camera/cache changes, and direct staging
across compact/fallback, opaque/translucent and split-transfer batches. A deliberate
zero-vertex bundle mutation failed the image test and was restored.

- GPU + diagnostics workspace suite: 1,195 passed, zero failed, 13 existing
  ignored tests. Existing private attribution assertions and CPU goldens remain.
- Strict workspace all-target clippy with the same GPU/diagnostics features.
- Workspace format check and CPU-only render crate check.
- Local viewer release build against the updated engine.
- Actual GPU-surface window benchmark and PNG export at `vss --zoom 2`.

A default `cost_attribution` example feature-gating issue remained at the time
of this verification. This record does not establish that the unmodified
`cargo xtask check` passed.

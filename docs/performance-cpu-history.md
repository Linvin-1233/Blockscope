---
title: "CPU rendering and memory"
description: "Allocation peaks, CLI timings, streaming, and sparse parsing in earlier builds."
---

This archive records the builds and implementation status at each experiment date. References to the current build, `HEAD`, defaults, or subsequent work refer to that experiment, not the latest release. Runs used different builds and inputs. The allocation test measures heap allocations inside the test process; a CLI working set includes other process memory, so the peaks are not interchangeable. Current measurement guidance is in [Benchmark a render](/backend-selection).

## Allocation peak test

`crates/litematic/tests/memory.rs` measures peak heap allocation for `LitematicFile::parse_bytes` and `parse_bytes + into_scene`. It uses a process-global `GlobalAlloc` meter, so all scenarios live in one binary and run sequentially.

```bash
cargo test -p blockscope-core --test memory -- --nocapture
```

The fixtures are synthetic and compressed before the measured window. The `512^3` sparse fixture uses custom volume limits because the default 100M per-region limit rejects it. This is intentional: it measures the representation cost, not the admission policy.

Baseline on 2026-10-28, Windows x86_64, 48 GB host, `cargo test` debug profile:

| Fixture                 |        Blocks |    Parse peak | Parse + scene peak |
| ----------------------- | ------------: | ------------: | -----------------: |
| tiny `2^3` dense        |             8 |      76,406 B |           76,406 B |
| sparse `256^3`, 1 stone |  16.8M volume |  12,588,227 B |       12,588,227 B |
| sparse `512^3`, 1 stone | 134.2M volume | 100,668,611 B |      100,668,611 B |
| dense `256^3` stone     |         16.8M |  12,588,226 B |       12,588,226 B |

Re-verified after the review fixes on 2026-10-28: all four rows are byte-identical. The new `crates/nbt/tests/memory.rs` also pins the decoder's pre-allocation guard: a truncated NBT document that declares a 64M-element int array or a 1M-element list must stay below 1 MiB of allocation instead of reserving the declared size.

The sparse peak scales with bounding-box volume: `512^3` is 8x `256^3`, which is exactly the volume ratio. `parse+scene` adds no measurable peak because the packed array is moved into the scene rather than copied.

## CLI diagnostics

Measured with the release binary on the same host. `000001` is the 9.39M-block, `211^3` fixture. `render` used a color-only catalog, 1024x1024, supersample 2, 12 threads, and `--force-limits` because the default 5M-quad cap rejects the exact mesh. The rows below were re-measured on 2026-10-28 after the review fixes; peak working set is sampled every 20 ms, so expect roughly 10-15% run-to-run variation on the short `validate` cases.

| Command                                              | Peak working set | Notes                                               |
| ---------------------------------------------------- | ---------------: | --------------------------------------------------- |
| `validate 000001`                                    |           103 MB | parse + scene                                       |
| `validate 000002 --force-limits`                     |           176 MB | 50.65M blocks; 176-178 MB observed                  |
| `validate 000003 --force-limits`                     |           145 MB | 67.1M blocks; 140-145 MB observed                   |
| `validate 000004 --force-limits`                     |           140 MB | 67.1M blocks; 122-149 MB observed                   |
| `render 000001 --stream-mesh --force-limits`         |       433-435 MB | color-only, 11.1-11.4 s wall, 91.5M triangles       |
| `render 000001 --stream-mesh=off --force-limits`     |          7.68 GB | color-only, 11.9 s wall, same PNG as streamed       |
| `render 000001 --force-limits --client-jar`          |       **591 MB** | exact translucent spill, 17.0 s wall, same PNG hash |
| `render 000002 --force-limits --client-jar`          |           216 MB | default auto streaming, 4.1 s wall                  |
| `bench 000001 --force-limits`                        |           6.8 GB | historical full-mesh run; not re-measured           |
| `bench 000002 --force-limits --client-jar`           |           3.8 GB | historical full-mesh run; not re-measured           |
| synthetic sparse `1024^3`, 1 block, `--force-limits` |           495 MB | historical `validate` run; not re-measured          |

Earlier measurements of `validate 000002`/`000003`/`000004` were 132/130/115 MB; the earlier color stream measured 407 MB / 8.8 s. The 2026-10-28 comparison measured 176-178 MB for `000002` and 11.6-11.8 s for the color stream with both the reviewed build and the pre-review `HEAD` binary on the same host. That controlled comparison did not attribute the differences to the review changes.

The textured `000001` stream is 591 MB after the spill path was enabled; the earlier in-memory path peaked at 1.52 GB before spilling. The material set itself is about 227 MB; most of the remaining difference is the mesh chunk, resident tiles, and translucent triangles. The client-jar PNG SHA-256 is identical between `HEAD` and the review build.

The 18.9 GB client-jar full-mesh measurement reported in `docs/rendering.md` included more quads and did not describe the streamed path. The 2026-10-28 streamed color path measured 433-435 MB, compared with 7.68 GB for the full color-only path. At that stage, sparse-parser integration remained an experiment rather than a committed rewrite.

### CPU client-jar baseline (2026-11-06)

The color-only rows above are diagnostics, not a model of real use. On `000002`
the jar path has 17.3x more triangles (2.30M to 39.82M); on `000001` it has 2.5x
more translucent triangles (9.52M to 24.09M). Material and texture loading
added up to about 1.7 s for the 227 MB material set before rendering, with the
per-fixture timing scope specified below.

Measured on the R1 host with the release binary, CPU backend,
`--stream-mesh=on`, 1024x1024, supersample 2, 12 threads, `--force-limits`, and
`fixtures/private/texture/26.2-Fabric.jar`. Peak working set is sampled every
20 ms.

| Case            | Triangles | Parse    | Mesh      | Render    | PNG     | Total     | Peak     |
| --------------- | --------: | -------: | --------: | --------: | ------: | --------: | -------: |
| `000002` color  |     2.30M | 224.5 ms |   423.5 ms |   666.7 ms | 46.7 ms | 1,399.8 ms | 191.1 MB |
| `000002` jar    |    39.82M | 230.3 ms | 1,453.4 ms | 2,458.5 ms | 46.9 ms | 4,586.9 ms | 205.3 MB |
| `000001` color  |    91.57M | 203.5 ms | 5,472.5 ms | 6,933.9 ms | 64.6 ms | 12,714.7 ms | 433.7 MB |
| `000001` jar    |   128.63M | 198.3 ms | 5,349.3 ms | 12,421.6 ms | 64.5 ms | 19,736.8 ms | 580.6 MB |

`Total` is the CLI-reported total. For the jar rows it includes about 0.4 s
(`000002`) and 1.7 s (`000001`) of material and texture loading that is not part
of parse, mesh, render, or PNG. The peaks are 205 MB and 581 MB, not the
multi-gigabyte full-mesh path.

The jar triangle mix explains the render split:

| Case         |   Opaque | Cutout | Translucent |
| ------------ | -------: | -----: | ----------: |
| `000002` jar |  39.60M |  181k |         38k |
| `000001` jar |  84.68M | 19.87M |       24.09M |

Stage timing from a temporary instrumentation build. The timed run is about 9%
slower than the non-timed render on `000001`; use the ratios, not the absolute
sum.

| Case         | Project + bin |  Tile | Spill write | Translucent resolve | Assembly | Downsample |
| ------------ | ------------: | ----: | ----------: | ------------------: | -------: | ---------: |
| `000002` jar |        923 ms | 1,690 ms |      157 ms |                4 ms |    57 ms |       5 ms |
| `000001` jar |      2,586 ms | 3,866 ms |    2,853 ms |             4,171 ms |    50 ms |       5 ms |

`000002` is tile-bound. `000001` spends about 7.0 s in the translucent path,
more than half of its render time, and the spill write is serial on the main
thread. The library path behind the older full-mesh benchmark rows is not a
substitute for these streamed CLI numbers.

The streamed CLI color-only `000002` render is 667 ms here, not the roughly
214 ms measured through the four-chunk library path, because the streamed mesh
builder emits 432 32-page chunks for this fixture. That fixed per-chunk cost is
another reason not to use color-only bench results as a jar proxy.

`--greedy-mesh` with the jar was also measured: `000001` triangles changed by
-0.06% while mesh time grew 35% and render time grew 1%; `000002` triangles fell
1.2% while mesh time grew 73% and render time fell 3.5%. It remained opt-in in this build.

Commands:

```powershell
$exe = (Resolve-Path .\target\release\blockscope.exe).Path
$jar = (Resolve-Path .\fixtures\private\texture\26.2-Fabric.jar).Path
& $exe render fixtures\private\000001.litematic --client-jar $jar `
  --backend cpu --stream-mesh=on --width 1024 --height 1024 `
  --supersample 2 --threads 12 --force-limits --output .\out.png
```

### P0 CPU streaming changes (2026-11-06)

The first CPU P0 implementation targeted the client-jar hot path:

- Translucent spill writes run on a FIFO writer thread with a 16-part queue, so
  spill I/O overlaps opaque rasterization.
- The spill bucket reader decodes the next bucket while the current bucket is
  sorted and rasterized, using one reader plus the normal tile workers.
- Quads and triangles whose bounds lie entirely outside the image are dropped
  before binning, and tile rasterization no longer repeats the bounding-box
  intersection test for every binned candidate.

A temporary `BLOCKSCOPE_SYNC_SPILL` build switch disabled the writer overlap
and bucket read-ahead so both paths could be timed on the same binary. It has
been removed.

`000001` jar, 1024x1024 ss2, 12 threads, two alternating runs per mode:

| Mode                                |                   Render |               Wall |                 Peak |
| ----------------------------------- | -----------------------: | -----------------: | -------------------: |
| serial spill + serial bucket read   | 11,698 / 11,690 ms       | 21.73 / 21.75 s    | 580.6 / 580.1 MB     |
| writer overlap + bucket read-ahead  | 11,114 / 11,133 ms       | 20.70 / 20.60 s    | 579.8 / 579.7 MB     |

The controlled difference is about 4.9% render and 5.2% wall time, with no
measurable peak change. `000002` jar measured 2,701 / 3,011 ms serial versus
2,788 / 2,775 ms overlapped; its translucent layer is too small for a stable
signal. The PNG SHA-256 values for both fixtures are unchanged.

A post-change spot check on the same host measured `000001` jar render
9.42-9.79 s, total 16.86-17.79 s, peak 578-580 MB, and `000002` jar render
2.35 s, total 4.52 s, peak 205 MB. Both PNG hashes still match the pre-change
files. Treat these as point-in-time diagnostics; the alternating A/B above is
the attribution.

Three experiments were measured and reverted:

- Quad-level triangle setup: no render win and a slower `000002`.
- Adaptive mesh chunks sized by a quad budget: neutral speed, but peak rose by
  26-90 MB depending on the target.
- Batch texture preload with parallel PNG decode: no wall-time win even after
  preserving first-use texture ids; on `000001` the prefetch runs were
  0.7-1.1 s slower than the clean run, because the model pre-scan offset the
  decode gain.

Absolute run times drift with host state; use the alternating A/B table for the
P0 claim rather than comparing runs from different times.

### Fast CPU projection (2026-11-07)

This experiment stored the CPU screen-space quad table as f32 rather than f64
under `--precision fast`. `QuadRender` decreased from 128 to 80 bytes, reducing
projection writes and tile reads. The default `exact` path and its golden PNGs
were unchanged.

Same-process A/B with the client jar, alternating exact and fast iterations on
one parsed scene and mesh:

| Case | Exact median | Fast median | Gain |
| --- | ---: | ---: | ---: |
| `000002` jar | 2,403.8 ms | 2,007.4 ms | 16.5% |
| `000001` jar | 10,781.2 ms | 10,203.4 ms | 5.4% |

Peak working set on the CLI path: `000001` exact 575-579 MB, fast 546-549 MB;
`000002` is about 206 MB in both modes.

Fast mode is explicitly approximate. On the same 1024x1024 jar renders it
changed 297 pixels (0.028%, max channel delta 21, no alpha changes) on `000002`,
and 66,978 pixels (6.388%, max delta 180, 75 alpha pixels) on `000001`. It is
opt-in; use `exact` for byte-for-byte comparisons.

A hybrid fast point (f32 x/y with f64 depth) was also measured. It reduced the
`000001` difference only from 6.39% to 5.94% while cutting the `000002` gain
from 16.5% to 10.7%, so the simpler f32 point is the shipped fast path.

### Compact mesh quads (2026-11-07)

`Quad` no longer stores four float vertices. Grid positions are packed as
`i16` with a per-quad `scale`, axis normals as `i8` components, and UVs as four
Q12 pairs. Fluid, rotated, or otherwise non-grid vertices use per-page
`float_positions` and `float_normals` side tables. The packing only accepts a
value when `i16 / scale` reproduces the original f32 value (signed zero is
canonicalized), so rendered output is unchanged.

Measured with the client jar, release build:

| Case | Old mesh | New mesh | Change | Old mesh build | New mesh build |
| --- | ---: | ---: | ---: | ---: | ---: |
| `000002` jar | 3,897.5 MB | 2,909.0 MB | -25.4% | 1,136 ms | 1,403 ms |
| `000001` jar | 12,608.0 MB | 11,321.3 MB | -10.2% | 4,236 ms | 5,213 ms |

The gain depends on how many quads are on the grid. `000001` is dominated by
fractional plant and fluid geometry, which must stay in the float tables and is
therefore larger than the old uniform quad. Ranked medians of three alternating
runs measured mesh build CPU 20-25% higher. Streamed exact-render peaks were
about 204 MB (`000002`) and 565 MB (`000001`), slightly below the main build;
both PNG hashes match it exactly.

API change in the tested version: `Quad.vertices` and `Quad.normal` were
removed. Their replacements were `MeshPage::quad_positions` for positions,
`MeshPage::quad_normal` for normals, and `Quad::uvs` for UVs; `Quad::new` was
the construction entry point.

### Quantized mesh positions (2026-11-07)

`--quantize-mesh` keeps the compact 64-byte `Quad` layout but rounds every
position to a 1/1440 block grid, so `MeshPage::float_positions` normally stays
empty. 1440 is a common multiple of the model denominators (2, 3, 4,
5, 8, 9, 16), so vanilla fluid and plant vertices remain exact; arbitrary
rotations move each coordinate by at most 1/2880 block. It is opt-in because those rotations can
change edge pixels.

Measured against the compact exact build with the client jar:

| Case | Exact mesh | Quantized mesh | Change | Exact build | Quantized build |
| --- | ---: | ---: | ---: | ---: | ---: |
| `000002` jar | 2,909 MB | 2,868 MB | -1.4% | 1,373 ms | 1,408 ms |
| `000001` jar | 11,321.8 MB | 9,594.9 MB | -15.3% | 4,759 ms | 4,865 ms |

`000002` renders the same PNG hash and gains little because most of its quads
were already grid-packed. `000001` is fluid/plant-heavy: total mesh memory is
23.9% below the pre-compact build, and the streamed exact-render peak fell from
566.6 MB to 543.8 MB. The cost is 22,443 changed pixels (2.14%, max channel
delta 180, 31 alpha pixels). Mesh build CPU stays within about 3% of the exact
compact path. Use exact mode for golden or hash comparisons.

## CPU streaming pipeline (2026-11-07)

The 2026-11-07 CPU streaming build batched small mesh chunks before rendering, reused
per-tile bin allocations across chunks, and persisted the page capacity hint
across streamed chunks. `render` and the CPU `serve` path buffer small chunks
until 150,000 quads and pass larger chunks through; the mesh builder still emits
32-page chunks, so the mesh peak does not grow just because the render batch is
larger. Moving the hint out of `build_page_chunk` was the largest mesh change:
the `000001` jar mesh median fell from 5.5 s to 3.1 s without increasing the
resident page count. Bin lists reuse their allocations, but bins above 256
entries are shrunk to 128 on reuse so one dense chunk cannot pin the peak for
the rest of the render. The mesh crate also exposes owned-chunk streaming
variants, so the CLI moves pages instead of cloning every `Quad`.

The translucent spill encodes each triangle once and only patches the tile
index per record. Per-tile translucent sorting uses `sort_unstable_by` with the
original bin position as the tie-break, so equal depth keys keep their previous
order while the sort avoids the stable merge-sort allocation.

The same-host A/B compared baseline commit `219350b` with the experimental
build dated 2026-11-07: release, CPU, `--stream-mesh=on`, 1024x1024,
supersample 2, 12 threads, `--force-limits`, and `--no-file`. Runs alternated
between the binaries; PNG hashes were checked separately. “Current” in the
tables refers to this experimental build.

| Case | Baseline render | Current render | Render change | Baseline total | Current total |
| --- | ---: | ---: | ---: | ---: | ---: |
| `000002` color | 758.9 / 669.0 ms | 179.2 / 192.3 ms | median -74.0% | 1583.6 / 1416.3 ms | 964.2 / 990.5 ms |
| `000002` jar | 2250.2 / 2173.8 ms | 1929.0 / 1852.7 ms | median -14.5% | 4173.2 / 3989.3 ms | 3752.7 / 3634.8 ms |
| `000001` jar | 9438.9 / 9201.7 ms | 9377.7 / 8618.5 ms | median -3.5% | 16827.3 / 16603.0 ms | 14229.5 / 13639.4 ms |

`000002` color is the clearest case: the old streamed CLI path paid the
projection and tile barriers once per 32-page chunk; batching cuts 432 render
passes to roughly 16 at 150,000 quads. `000002` jar also benefits from the
smaller retained bin pool. `000001` jar is dominated by the translucent spill
and sort, but its mesh stage still drops from a 5.49 s median to 3.04 s,
cutting total wall time by about 16.6 percent.

Peak working set is 8-13 percent above the baseline because the render batch
and bin pool are slightly larger; it remains far below the old spilled
in-memory path:

| Case | Baseline peak | Current peak |
| --- | ---: | ---: |
| `000002` color | 175.2 MB | about 199 MB |
| `000002` jar | 205.6 MB | 231.5 MB |
| `000001` jar | 585.9 MB | 636.6 MB |

The unstable sort was isolated with two binaries built from the same tree, one
with the stable sort and one with the tie-break sort. On `000001` jar:
stable 9,490.1 / 10,305.4 ms, tie-break unstable 9,132.2 / 9,615.2 ms, a 5.3%
median render reduction. PNG SHA-256 values are unchanged:

| Case | SHA-256 |
| --- | --- |
| `000002` color | `92F1244E88CF2F390B24A239419B5C8D4B732206303AEA22C525085D9D1C0BB3` |
| `000002` jar | `38250F5E3A96F6488CB48368AC373E24620B7339658FB4857C73D981AF56B328` |
| `000001` jar | `D143DA27D670E887AE25C4313CE331E1F22066F98D119659879764A0F5C28CCC` |

### CPU texture sampling fast path (2026-11-07)

The tested nearest-sampling implementation bypassed `repeat` and `rem_euclid` when both UV
components are inside `0..1`, which is the common case for model faces. The
fast path keeps the same texel index and wrap behavior, including the rare
f32 multiplication that rounds up to the texture width.

Controlled A/B with the same tree before and after the change, `000001` jar,
12 threads, 1024x1024, supersample 2, default streaming:

| Metric | Before | After |
| --- | ---: | ---: |
| Render | 9058.9 / 9416.1 ms | 9150.1 / 8834.5 ms |
| Tile stage (one timed run) | 3.50 s | 3.35 s |
| `000002` jar render | 1882.8 / 1957.2 ms | 1933.2 / 1839.0 ms |

The `000001` render median fell by about 2.7 percent and the tile stage by
about 4 percent. `000002` is within run noise. PNG SHA-256 values are
unchanged.

`BLOCKSCOPE_STREAM_TIMING=1` prints the project, spill, tile, resolve, assembly,
and downsample stage timings; `BLOCKSCOPE_TRANSLUCENT_BUDGET` overrides the
in-memory translucent triangle budget for diagnostics. A stage trace on
`000001` jar measured project 2.0 s, tile 3.4 s, and resolve 2.8 s, with only
0.04 s waiting for the spill writer. The spill writer is therefore not the
critical path, and parallel spill writers were not pursued.

### Rejected CPU experiments (2026-11-07)

| Attempt | Result | Verdict | Why |
| --- | --- | --- | --- |
| Camera-depth buckets for opaque early-Z (`BLOCKSCOPE_CPU_DEPTH_BUCKETS=16/32/64`) | `000002` jar render 2,333-2,654 ms off versus 2,757-3,944 ms on | reverted | Extra bins and scatter cost outweighed any early-Z saving; depth testing was not the limiting fragment cost. |
| f32 edge/barycentric rasterizer for `--precision fast` | `000002` jar median 1,797.7 ms exact versus 1,757.1 ms fast (2.3%, within run noise); 0.779% pixels differ, max delta 21 | reverted | The tile path is memory and setup bound; the extra approximation did not buy a stable win. The existing fast point-storage mode remains. |
| Flat CSR bins with a counting pass plus fill | `000001` jar render 10.5-10.8 s versus 9.4-9.6 s with reused `Vec<Vec<u32>>` bins; peak 589 MB versus 676 MB | not used | The memory win was real, but the extra pass and scatter cost about 1 s. The bounded bin-capacity reuse keeps the peak near 637 MB without that regression. |
| 64-page mesh chunks | `000001` jar mesh 4.6 s versus 5.9 s at 32 pages; total 16.1 s; peak 929 MB | not kept | The larger page chunk raises the peak by about 250 MB. Persisting the page capacity hint gives the mesh speedup at 32 pages. |
| Render splitting inside a mesh chunk at 100k/150k quads | `000001` jar render 12.0-15.9 s versus 9.4-9.6 s with whole-chunk renders | reverted | Smaller render batches revisit the resident tile buffers more often; extra tile passes cost more than the smaller working set saves. |
| Part-outer opaque/cutout tile scheduling | `000001` jar tile 7.2-7.5 s versus 3.4-3.8 s; render 12.5-14.3 s versus 9.1-9.4 s | reverted | One thread scope and one tile-buffer setup per projection slice cost more than the improved quad-table locality saves. |
| Pairing two translucent buckets per render batch | `000001` jar render 9.2-10.0 s versus 9.1-9.4 s; bucket render improved but bucket read wait rose from 0.77-0.78 s to 1.02-1.64 s | reverted | Two buckets per batch improved tile load balance but the larger read-ahead could not finish before the render, so the gains cancelled. |
| `BUCKET_TILES=8` translucent spill buckets | resolve 2.64-2.84 s versus 2.82-2.99 s; peak 829 MB versus 641 MB | reverted | Larger buckets improved bucket-render balance but raised the peak by about 190 MB for no stable wall-time win. |
| 128px tiles at 2048 internal | tile 4.25 s versus 3.58 s; resolve 2.98 s versus 2.81 s; render 9.49 s versus 8.88 s | reverted | The larger tile buffers lose more cache locality than the lower per-tile overhead saves. |
| 1 MB bucket buffer plus block record decode | resolve unchanged at about 2.8 s | reverted | The reader is already overlapped and is not the critical path; the extra buffer and decoding code did not pay for itself. |

A small-bbox triangle fast path was also proposed, but a prior measurement
showed no gain and a slowdown, so it was not retried.

## Review-fix performance check (2026-10-28)

The 2026-10-28 review fixes did not change the single-view render hot path.
The pre-review `HEAD` binary (`6b5a680`) and the reviewed build were compared
on the same host with identical commands. “Current” below denotes the reviewed
build from that date:

| Case                                             |                                           `HEAD` |                 Current |
| ------------------------------------------------ | -----------------------------------------------: | ----------------------: |
| `000001` color stream, 1024x1024 ss2, 12 threads |                        11.65-11.75 s, 434-438 MB | 11.1-11.4 s, 432-435 MB |
| `000001` client jar stream, same settings        |                                16.98 s, 591.0 MB |       17.00 s, 590.8 MB |
| PNG SHA-256, client jar                          |                              `7D7E583F...C5D687` |     `7D7E583F...C5D687` |
| NBT allocation test rows                         | 76,406 / 12,588,227 / 100,668,611 / 12,588,226 B |               identical |

The color-stream difference is within host noise; no path regressed. The `000001` client-jar image is byte-identical. The current full-mesh color path measured 7.68 GB / 11.9 s and produced the same PNG SHA-256 as the streamed path; it was not re-run on `HEAD` because the full-mesh path is unchanged and costs about 8 GB per run.

The reviewed multi-view implementation batched by a 256 MiB output-byte budget and wrote each view before starting the next batch. At 1024x1024 (4 MiB RGBA) and 2048x2048 (16 MiB RGBA), the thread budget remains the limiting factor, so normal multi-view parallelism is unchanged. At 4096x4096 (64 MiB RGBA), a batch is capped at four views instead of retaining every output; this is the intended memory tradeoff and is covered by `view_batch_budget` unit tests.

The reviewed supervisor moved input hashing from its event loop to a dedicated
thread and reused caller-supplied `input.hash` for routing. No end-to-end
render throughput measurement was recorded for this change; the renderer
remained the measured bottleneck.

## Textured render memory

Texture memory is not the dominant cost. For `000001` with the client jar:

- the material set is about 227 MB;
- 12.59M translucent triangles were retained for the per-tile depth sort;
- each `Triangle` was 112 bytes, so the retained triangles were about 1.41 GB;
- streamed rendering peaked at 2.28 GB before the compact layout.

The compact `Triangle` implementation stored projected screen points as f32 and omitted the always-translucent layer tag. The depth key stays f64, so the sort order is unchanged; the struct is 72 bytes and the regression test in `crates/render/src/rasterizer/project.rs` pins that ceiling. The in-memory translucent path measured 1.52 GB before spilling was implemented.

Above 262,144 retained triangles, the streamed renderer spills exact records to temporary bucket files and processes one bucket at a time. Re-measured after the review fixes, `000001` with the client jar peaked at 591 MB in 17.0 s with the same PNG SHA-256 as `HEAD` (the previous 618 MB / 16.2 s row was from an earlier host/build state). The temporary directory is removed when the render finishes.

In this version, `render` defaulted to `--stream-mesh=auto`, with the same
streaming behavior as `on`; `--stream-mesh=off` selected the full-mesh path.
The default therefore avoided the measured 18.9 GB full-mesh peak without an
additional flag.

## Reproducing the CLI peak

Windows PowerShell, sampling the child working set every 20 ms:

```powershell
$exe = (Resolve-Path .\target\release\blockscope.exe).Path
$p = Start-Process -FilePath $exe -ArgumentList @(
  'render', 'fixtures\private\000001.litematic',
  '--output', "$env:TEMP\peak.png",
  '--width', '1024', '--height', '1024', '--supersample', '2',
  '--threads', '12', '--stream-mesh', '--force-limits'
) -PassThru -NoNewWindow
$peak = 0
while (-not $p.HasExited) {
  try {
    $p.Refresh()
    if ($p.WorkingSet64 -gt $peak) { $peak = $p.WorkingSet64 }
  } catch {}
  Start-Sleep -Milliseconds 20
}
$p.WaitForExit()
"exit=$($p.ExitCode) peakMB=$([math]::Round($peak / 1MB, 1))"
```

The historical full-mesh measurement used `bench` with the same file and without
`--stream-mesh`. It was excluded from the default CI gate and provided a
diagnostic comparison with the streamed path.

## Sparse-parser prototype

The prototype in `crates/litematic/examples/sparse_probe.rs` scanned the gzip
stream twice. The first pass recorded region headers and `BlockStates` offsets;
the second decoded packed words without retaining the decompressed document or
long array. It counted non-zero palette values but did not construct a scene
or validate palette indices.

```bash
cargo run --release -p blockscope-core --example sparse_probe -- path\to\file.litematic --dense
```

Measured on 2026-10-28 with the release example:

| File                               | Dense parse peak | Stream probe peak | Dense parse | Stream decode |
| ---------------------------------- | ---------------: | ----------------: | ----------: | ------------: |
| synthetic sparse `512^3`, 1 block  |    100,668,608 B |         141,739 B |     48.4 ms |       97.7 ms |
| synthetic sparse `1024^3`, 1 block |    805,311,680 B |         141,739 B |    354.6 ms |      689.5 ms |
| `000001` (9.39M blocks)            |     83,846,504 B |         141,711 B |    120.4 ms |       20.3 ms |

The probe peak is constant at about 142 KB. The sparse case is about 2x slower because it decodes every value from a second gzip pass; the dense fixture is faster because it avoids building the NBT tree.

The decision at the time was to proceed with an integration experiment. Peak
reduction exceeded the 50 percent criterion. The report described sparse parse
time as under 2x; the rounded table values are approximately 2x and do not
establish a strict bound for both sparse fixtures. This was not a production
parser. The proposed integration scope covered `RegionStates`, canonical scene
hashing, and parity tests. The prototype's `occupied_nonzero` counter differed
from `non_air` when the palette had a non-zero default entry; integration
required the palette default and preservation of diagnostics.

---
title: "GPU, video, and SIMD"
description: "Early GPU selection, frame sessions, UV caching, and parser experiments."
---

This archive records the builds tested on the dates in each section, including their backend policies, budgets, implementation status, and experimental recommendations. These historical descriptions do not establish current behavior. Current rules are documented in [Backend selection](/backend-selection); the [service latency study](/performance-preview) distinguishes frame-loop totals from individual request latency.

## GPU backend baseline (2026-11-05)

This baseline predates the GPU optimizations. The Windows test used 12 threads, 48 GB of RAM, and an NVIDIA GTX 1650 SUPER (4 GB). Settings: release build, D3D12, built-in colors, 1024 × 1024 output, 2× supersampling, and `--force-limits`. The CLI defaulted to `cpu` at the time; the 2026-11-06 results below record the transition to `auto`.

Build and run:

```powershell
cargo build --release -p blockscope-cli --features gpu

$exe = (Resolve-Path .\target\release\blockscope.exe).Path
& $exe bench fixtures\private\000002.litematic --backend cpu --iterations 3
& $exe bench fixtures\private\000002.litematic --backend gpu --iterations 3
& $exe bench fixtures\private\000001.litematic --backend cpu --iterations 1
& $exe bench fixtures\private\000001.litematic --backend gpu --iterations 2
```

End-to-end:

| Case | CPU 12t | CPU 2t | GPU | Notes |
|---|---:|---:|---:|---|
| `000002` render | 190 ms | 341 ms | 201 ms | GPU 6% slower than CPU 12t |
| `000002` render + PNG | 235 ms | 385 ms | 245 ms | GPU 4% slower than CPU 12t |
| `000001` render, full mesh | 7,046 ms | - | 14,881 ms | GPU 2.1x slower |
| `000001` end to end | about 11.3 s | - | about 18.7 s | includes parse, mesh, render, PNG |

`000001` used 87.9M quads in this build. The GPU path requires the full mesh, so
it also chooses the 7.68 GB color-only memory peak instead of the 433 MB
streamed peak.

GPU stage timings from the last iteration of a three-iteration `000002` run:

| Stage | Time |
|---|---:|
| setup | 0.7 ms |
| atlas build/upload | 0.1 ms |
| CPU projection/cull | 81.0 ms |
| CPU vertex encode | 59.7 ms |
| buffer upload | 28.4 ms |
| opaque draw | 0.8 ms |
| translucent sort/draw | 0.6 ms |
| readback | 6.9 ms |
| resolve | 2.2 ms |
| total | 199.2 ms |

GPU drawing accounted for under 1% of render time. CPU projection, vertex
expansion, and upload accounted for about 85%; the G2 instancing experiment
targeted these costs.

GPU parity in this baseline on the 96x96 reference scenes:

| Scene | Differing pixels | Max channel delta | Alpha mismatch |
|---|---:|---:|---:|
| opaque/cutout/translucent | 1,021 / 9,216 (11.1%) | 1 | none |
| solid background | 815 / 9,216 (8.8%) | 1 | none |
| textured nearest | 0 | 0 | none |
| textured linear (M4 host) | 44 / 9,216 | 1 | none |

The 0.1% gate was a second-generation target, not a measured property of this
baseline. G2 and G5 were intended to reduce the differences or document a
measured exception.

### Shared texture storage (2026-11-05)

The tested `TextureSet` stored `Arc<Texture>` entries, so cloning it for a material
snapshot only increased reference counts. The `000001` client-jar stream peaked at
581.4 MB, within the 591 MB baseline's run-to-run variance; the live material
set is dropped before rendering, so the steady peak does not include a second
copy. The change removes the transient texture copy during snapshot creation and
is required for the process-wide GPU atlas cache. The measurement used the same streamed client-jar render as the 591 MB row
in the [CPU archive](/performance-cpu-history).

The GPU atlas cache is keyed by a weak texture-set identity. Its byte cap is
one quarter of the 60% VRAM working set, clamped to 64-512 MiB; the session
also includes the atlas in its admission check. On `000002 --client-jar`, the
first GPU render spent 1,037 ms building/uploading the atlas; the next render
reported `atlasCacheHit=true` and 4 microseconds. The second view of the same
material snapshot therefore reuses the atlas instead of repacking 227 MB of
textures.

### Instanced opaque/cutout path (2026-11-05)

The instanced build uploaded one 92-byte `GpuQuad` per opaque/cutout quad
instead of six projected 36-byte vertices. The vertex shader performed the
camera transform, UV decode, AO, and quad expansion. Translucent geometry
still used the CPU-projected path; its replacement was assigned to G5.

`000002`, color-only, 1024x1024, ss2, 12 threads, median of 3:

| Path | Render | Render + PNG | Mesh |
|---|---:|---:|---:|
| CPU 12t | 197.0 ms | 242.7 ms | 235.2 ms |
| GPU instanced | 116.3 ms | 161.2 ms | 228.9 ms |

GPU stage timings for the same run: encode 70.4 ms, translucent projection
11.5 ms, upload 11.3 ms, draw 1.0 ms, readback 5.3 ms, resolve 2.1 ms, total
113.1 ms. In this measurement, the GPU render was faster than the 12-thread CPU render.

`000001`, full mesh, color-only, one iteration:

| Path | Render | End to end |
|---|---:|---:|
| GPU instanced | 8,650 ms | about 12.5 s |
| Previous GPU path | 14,881 ms | about 18.7 s |
| CPU 12t | 7,046 ms | about 11.3 s |

On the large fixture the remaining GPU cost is dominated by CPU instance
encoding (2.94 s), translucent projection (1.13 s), and the old translucent
sort/draw (2.81 s). The full-mesh 7.68 GB peak motivated the subsequent G3
streaming experiment.

### GPU streaming (2026-11-05)

In this build, `render --backend gpu --stream-mesh=on` built page chunks and
passed them to `GpuRenderSession` without retaining the full mesh. `000001`, color-only,
1024x1024, ss2, 12 threads, `--force-limits`:

| Metric | Value |
|---|---:|
| Peak working set | 1,678 MB |
| Wall time | 11.27 s |
| Render | 5.10 s |
| Mesh | 5.04 s |
| PNG | 65.6 ms |
| Triangles | 91.6M |

The run passed the 2 GB memory gate but missed the 10 s wall-time gate. The remaining
cost is the 32-page mesh chunk policy (P0) and the 9.5M retained translucent
triangles in the old GPU path (G5/WBOIT). `--stream-mesh=auto` and `on` produce
byte-identical PNGs to the full-mesh GPU path on the CLI fixture.

Multi-view GPU jobs use one `GpuRenderSession` and one mesh build:

| Case | Wall | Peak working set |
|---|---:|---:|
| `000002`, 1 view | 1.38 s | - |
| `000002`, 2 views | 1.40 s | - |
| `000002`, 12 views | 3.15 s | 943 MB |

Views are batched by the 60 percent VRAM target budget minus atlas and staging
headroom. On the reference host, the 12 views at 1024x1024 ss2 required two
sessions, with one mesh build for the job and one upload per session.

### GPU translucent depth buckets (2026-11-05)

Translucent triangles above 262,144 entries spill into 128 camera-depth bucket
files instead of being retained in one vector. `000001` GPU streaming,
color-only, 1024x1024, ss2, 12 threads:

| Metric | Before buckets | After buckets |
|---|---:|---:|
| Peak working set | 1,678 MB | **499 MB** |
| Wall | 11.27 s | 11.35 s |
| Render | 5.10 s | 5.16 s |
| PNG SHA-256 | `42309C9F...` | unchanged |

The 9.5M translucent triangles are written to depth buckets and read
far-to-near in bounded sub-batches. The 10 s wall gate is still mesh-bound
(5.08 s); the bucket reader and per-bucket sort are not the bottleneck.

### WBOIT capture (2026-11-05)

The WBOIT build drew translucent buckets into `Rgba16Float` accumulation and revealage
targets with depth test on and depth write off; a full-screen composite pass
resolves them over the opaque color target. Revealage is RGBA rather than
R16Float because WebGPU needs a per-fragment source alpha for
`OneMinusSrcAlpha`.

`000001` GPU streaming, color-only, 1024x1024, ss2, 12 threads:

| Metric | Old translucent path | WBOIT |
|---|---:|---:|
| Peak working set | 499 MB | **538 MB** |
| Wall | 11.35 s | 12.20 s |
| Render | 5.16 s | 5.34 s |
| PNG | identical to pre-bucket | visually similar, not byte-identical |

The 9,216-pixel parity scene keeps a maximum channel delta of 1 but still has
1,039 differing blended pixels, so the 0.1% tolerance remained unmet in this
experiment. The extra ~39 MB and ~0.2 s are the two half-float targets
plus the composite pass.

`000001` with the client jar, GPU streaming, 1024x1024, ss2, 12 threads:

| Metric | Value |
|---|---:|
| Peak working set | 656 MB |
| Wall | 22.64 s |
| Render | 12.21 s |
| Mesh | 6.32 s |
| Parse | 0.37 s |
| Triangles | 127.2M (24.1M translucent) |

The 3 GB memory gate passes; the 15 s wall gate does not. The gap is the
24.1M translucent triangles (projection + WBOIT fill) and the 6.3 s streamed
mesh. The result did not meet the wall-time target. Calibration
defaults are 128 depth buckets, a 262,144-triangle in-memory/read cap, and the
WBOIT weight `0.03 / (1e-5 + depth^4)` clamped to `1e-5..3000`.

## GPU performance path final results (2026-11-06)

By 2026-11-06, `auto` was the default backend for the CLI, `bench`, and `serve`.
The tested policy was deterministic for a machine description and selected the
GPU only when the calibrated estimate predicted a performance advantage:

- CPU cost per quad and per internal pixel is scaled by
  `(12 / per_view_threads)^0.35` from the reference host; multi-view jobs split
  the thread budget across views.
- GPU cost includes device/target setup, readback, per-quad encode/upload/draw,
  and a 10 percent streaming overhead.
- The GPU is rejected without a hardware adapter, with a software adapter,
  above the f32-safe scene span, above the 60 percent VRAM working set, or for
  meshes below 10,000 quads.
- When the process-wide GPU context is not initialized, a single-view job on a
  CPU with eight or more threads is kept on the CPU. Shader compilation and
  device setup cost a few hundred milliseconds, which a one-shot CLI render
  cannot amortize; multi-view jobs amortize it across views, and a warm process
  that already paid setup can still choose the GPU.
- A predicted win requires a 5 percent margin, so setup noise cannot flip the
  decision.

The 60 percent VRAM budget uses the platform probe where available and a
conservative floor otherwise: 2 GiB for discrete adapters and 1 GiB for
integrated or virtual adapters. `BLOCKSCOPE_GPU_VRAM_BYTES` overrides the probe.
In this version, Linux read `/sys/class/drm/*/device/mem_info_vram_total`;
Windows and macOS used the floor. The session admits targets, readback, one 32 MiB
staging batch times three slots, and the atlas inside that budget. Larger page
chunks are split into bounded instance uploads.

R1 was the reference measurement host: [AMD Ryzen 5 5500](https://www.amd.com/en/support/downloads/drivers.html/processors/ryzen/ryzen-5000-series/amd-ryzen-5-5500.html) (6 cores / 12 threads) and GTX 1650 SUPER, Windows D3D12, release
build, color-only, 1024x1024, supersample 2, `--force-limits`. Render and total
medians are from three iterations; total includes PNG.

| Case | CPU render | auto render | CPU total | auto total | backend used |
|---|---:|---:|---:|---:|---|
| `000002`, 12 threads | 259.0 ms | 224.6 ms | 312.7 ms | 279.4 ms | cpu |
| `000002`, 2 threads | 437.1 ms | 148.3 ms | 491.7 ms | 199.7 ms | gpu |

On 12 threads `auto` keeps the one-shot render exact on the CPU: the warm GPU
render is 190.2 ms, but the first GPU render in a fresh process is 535.5 ms
because it pays shader compilation and device setup. On 2 threads the GPU wins
even with setup. `auto` reports `backendUsed`, so the caller can always tell.

Commands:

```powershell
cargo build --release -p blockscope-cli --features gpu
$exe = (Resolve-Path .\target\release\blockscope.exe).Path
& $exe bench fixtures\private\000002.litematic --backend auto --threads 12 --iterations 3 --force-limits --json
& $exe bench fixtures\private\000002.litematic --backend cpu  --threads 12 --iterations 3 --force-limits --json
& $exe bench fixtures\private\000002.litematic --backend auto --threads 2  --iterations 3 --force-limits --json
& $exe bench fixtures\private\000002.litematic --backend cpu  --threads 2  --iterations 3 --force-limits --json
```

Explicit GPU full-mesh `render` finished a single view in 1.84 s and two views
in 1.71 s wall, inside the 1.3x two-view gate. Twelve `auto` views were batched
by the VRAM budget and finished in 3.42 s with a 1006.7 MB peak. Multi-view jobs
amortize setup across views, so the policy uses the GPU even on a strong CPU;
single-view `auto` keeps the exact CPU on 12 threads.

`000001` auto streaming (`--backend auto`, default `--stream-mesh=auto`) on the
12-thread host selects the CPU for exact one-shot output:

| Case | Wall | Peak working set | Render | Mesh |
|---|---:|---:|---:|---:|
| color-only | 15.03 s | 473 MB | 6.80 s | 5.45 s |
| client jar | 20.42 s | 619 MB | 12.08 s | 5.33 s |

Explicit `--backend gpu` measured 14.64 s / 502 MB for color-only and
19.83 s / 655 MB for the client jar. The difference is within run-to-run noise,
so `auto` keeps the byte-exact CPU on this strong host. The 2 GB and 3 GB memory
gates pass. The 10 s and 15 s wall gates do not; the remaining cost is page-chunk
meshing and CPU/WBOIT translucent work. These are recorded as not met.

Parity on the 96x96 GPU scenes, D3D12, max channel delta 1:

| Scene | Differing pixels | 0.1% target |
|---|---:|---|
| translucent hybrid | 1,039 / 9,216 (11.3%) | not met |
| opaque/cutout | 842 / 9,216 (9.1%) | not met |
| textured opaque | 245 / 9,216 (2.7%) | not met |

Alpha coverage matches exactly in all three. The spec's 0.1 percent
differing-pixel target is therefore not met on this driver; the maximum channel
delta target (2) was met. The parity tests retained a 15 percent regression cap
and recorded the measured values. The CPU backend remains the
byte-exact reference and the explicit exactness override.

## GPU frame session (2026-11-06)

This version introduced `GpuFrameSession` for video export with resident
geometry. It uploaded each opaque/cutout quad once and retained the vertex
buffers for the session lifetime. Each frame updated the camera uniform and
re-projected the translucent layer without re-uploading the complete mesh.

Measured with the release build, 12-thread host, GTX 1650 SUPER, D3D12,
color-only materials, 256x256, supersample 1, 12 yaw frames, sphere fit on:

| Input | 12-frame full renders | 12-frame resident session | Speedup | Resident bytes |
|---|---:|---:|---:|---:|
| `000002` | 2,567.9 ms | 413.5 ms | 6.21x | 201.9 MB |

Both time columns are totals for the 12-frame loop; divide by 12 for the
per-frame average.

The resident geometry is a hard VRAM constraint: `000001` color-only needs
about 7.27 GB for the instance table plus targets, above the 1.29 GB working-set
budget on this host, so the session returns `BACKEND_UNAVAILABLE` instead of
attempting an allocation. The streaming `GpuRenderSession` remained the
non-resident rendering path. Bounded frame batches were a proposed alternative,
not an implemented capability of this experiment.

Run the diagnostic with:

```powershell
cargo run --release -p blockscope-cli --features gpu --example frame_session_bench -- `
  fixtures/private/000002.litematic
```

This is a diagnostic, not a CI gate. The existing GPU parity and frame-loop
tests protect correctness.

### Animate CLI (2026-11-06)

`blockscope animate` drives the resident frame session end to end. Measured on
the same host and release build, `000002` color-only, 128x128, supersample 1,
12 threads, 60 frames at 4 fps, sphere fit on, ffmpeg 9.0.2:

| Backend | Mesh | Render | Encode | Total |
|---|---:|---:|---:|---:|
| CPU | 328.3 ms | 5,553.0 ms | 37.6 ms | 6,248.9 ms |
| GPU resident session | 460.2 ms | 2,989.1 ms | 68.0 ms | 4,856.4 ms |

The GPU session renders the frame loop 1.86x faster and the complete command is
1.29x faster. Short clips can still be faster on the CPU because the resident
session pays its upload/setup cost up front: 12 frames at the same size measured
1,861 ms on CPU versus 2,089 ms on GPU. `000001` color-only cannot hold the
resident instance table and `--backend auto` falls back to the CPU; explicit
`--backend gpu` reports `BACKEND_UNAVAILABLE`.

The command uses an external ffmpeg. MP4 is H.264/yuv420p with an opaque
background and even dimensions; GIF is a two-pass palette encode with optional
1-bit transparency.

### Video frame-loop memory and speed (2026-11-07)

Measured on the same host, release build, ffmpeg 2026-03-12-git, with a
41,127-block private fixture and the 26.2 client jar: 1024x1024, supersample 2,
60 fps, 600 frames, GPU backend and NVENC via `--encoder auto`.

Readback reuse (`GpuFrameSession` owns one readback buffer and resolves directly
from the mapped range):

| Metric | Before | After |
|---|---:|---:|
| Peak process RSS | 260.2 MiB | **179.8 MiB** |
| Peak private bytes | 379.9 MiB | 364.9 MiB |
| Total time | 11.15 s | **9.69 s** |

Resident translucent geometry (pre-extract translucent quads instead of
scanning every page per frame), interleaved 3x A/B under the same load:

| Metric | Baseline median | Resident median |
|---|---:|---:|
| `projectUs` | 4.21 s | **3.12 s** |
| Total command time | 11.51 s | **10.61 s** |

After both changes, three runs measured a median 183.9 MiB peak RSS and
370.0 MiB peak private bytes. GPU VRAM delta stayed in the 260-330 MiB range,
within measurement noise; the readback and resident changes target host memory
and CPU-side per-frame work, not VRAM. External ffmpeg peaked around 190 MiB
working set.

Rejected video-path experiments:

| Idea | Result | Verdict |
|---|---|---|
| Parallel translucent projection per frame | `projectUs` 3.33 -> 4.18 s | reverted; thread setup cost exceeded the gain |
| Reused translucent vertex buffer | `translucentUs` 1.10 -> 0.72 s, total within noise | reverted; no user-visible win |
| Specialized 1x/2x resolve loops | `resolveUs` unchanged within noise | reverted |

Large fixture limit: `000001` (211x211x211, 9.39M blocks) builds about 128.6M
triangles and exceeds the default mesh limit. A 10-frame probe at 1024x1024,
supersample 2, with the 26.2 client jar and `--sphere-fit` measured 12.0 s per
frame on the CPU, 5.6 s mesh time, 10.55 GiB peak RSS, and 11.98 GiB peak
private bytes. Extrapolated 600 frames would take about two hours; the resident
GPU session cannot hold the instance table. The full run was not executed.

NVENC CQ is not equivalent to x264 CRF. Calibrating low/medium/high to
CQ 32/28/23 gives:

| Quality | NVENC size (600 frames) | NVENC SSIM | libx264 reference |
|---|---:|---:|---|
| low | 7.9 MB | 0.941 | SSIM 0.918 |
| medium | **13.3 MB** | **0.959** | 11.3 MB, SSIM 0.957 |
| high | 21.2 MB | 0.976 | SSIM 0.973 |

Medium output dropped from 21.2 MB to 13.3 MB (-37%) while matching libx264
medium visual quality. SSIM values are from a static frame against the GPU
render; the libx264 medium size is the full 600-frame output, while the low and
high libx264 sizes were not recorded. Video quality varies with motion and
content.

## Model UV cache (2026-11-07)

The tested `PaletteTables` cached the Q12-encoded UVs of every model quad once per
resolved palette entry. Mesh building still computes block-local positions, but
it no longer calls `encode_uv` for every emitted block quad.

Full-mesh `000002` with the client jar, CPU, 12 threads, 16 alternating `bench`
runs:

| Path | Mesh median | Range |
|---|---:|---:|
| Re-encode UVs per quad | 1,249.8 ms | 1,110.3-1,433.0 ms |
| Cached Q12 UVs | 1,133.1 ms | 1,019.5-1,318.6 ms |

The cached path is 9.3% lower at the median. The two fixtures checked (`000002`
and `000001`, client jar, 1024x1024, supersample 2) produce byte-identical PNG
SHA-256 values before and after the change.

Caching the scaled corner offsets as well was also measured. It added 48 bytes
per model quad to the working set and reduced the combined gain to 1.3%, so only
the UV cache is kept.

## SIMD investigation (2026-11-07)

The `perf/simd-rasterizer` branch evaluated explicit AVX2 kernels for the CPU
render path. They provided no stable benefit on the tested workload. Hot loops
were dominated by per-triangle and per-quad setup rather than arithmetic over
long contiguous runs, so the experimental kernels were reverted.

### Stage-time distribution

`000002` with the client jar, CPU backend, `--stream-mesh=on`, 1024x1024,
supersample 2, 12 threads, and `--force-limits`. Stage timings came from a
temporary instrumentation build; the render column is the CLI total.

| Stage | Wall |
|---|---:|
| Project + bin | 804-844 ms |
| Tile rasterization | 1,336-1,343 ms |
| Assembly (encode + copy) | 43-47 ms |
| Translucent resolve | 3 ms |
| Render total | 2,331-2,384 ms |

Mesh building in the same run is about 1.4 s wall. The sampled page breakdown
shows the inner block loop is dominated by model iteration and culling (41%),
quad push and allocation (19%), ambient occlusion (17%), and vertex creation
(12.5%). Each of those is branch-heavy, and the largest SIMD-able share is
well under half of the mesh stage.

### SIMD lane utilization

The rasterizer was instrumented to count triangle invocations, rows, and
non-empty rows on `000001` with the client jar:

| Counter | Value |
|---|---:|
| Triangle rasterize calls | 142,936,956 |
| Rows visited | 735,406,071 |
| Non-empty rows | 334,038,619 |
| Pixels tested | 597,506,052 |

That is 1.79 tested pixels per non-empty row. A four-lane row kernel almost
always falls through to its scalar tail, so it cannot repay its setup cost.
The same distribution holds on `000002` (133.0M tested pixels over 33.7M
triangles). SIMD across triangles would need a batched setup that preserves
draw order; that is a rasterizer redesign, not a local kernel change.

### Rejected attempts

| Attempt | Result | Verdict | Why |
|---|---|---|---|
| AVX2 four-pixel row rasterizer | `000002` render 2,110-2,201 ms vs baseline 2,057-2,273 ms | reverted | No stable win; rows average under two pixels. |
| AVX2 four-vertex quad projection | Kernel 2.897 ms -> 2.773 ms per 200k quads (4.5%); project CPU 3,612 ms -> 3,672 ms end to end | reverted | The kernel is a small part of projection, and the target-feature call boundary erased the gain. |
| Batched two-quad / four-triangle setup | `000002` tile 1,800-2,033 ms vs baseline 1,356-1,622 ms; render 2,807-3,148 ms vs 2,374-2,745 ms | reverted | Copying triangle inputs and prepared setups between passes cost more than the shared bounds/edge work; the single-triangle path was already inlined and kept inputs in registers. |
| AVX2 four-triangle setup kernel | 400k batches: scalar 27.6 ms, AVX2 40.2 ms | reverted | Lane assembly, stores, and scalar clipping outweighed the four-wide arithmetic on the reference Zen 2 host. |
| Six-face cull mask in `PageGrid::fill` | Full-mesh median 1,152.6 ms vs 1,144.1 ms over 8 alternating `bench` runs | reverted | Six face rules per cell is more neighbour work than the ~3.75 model quads per cell consume; the existing `occludes` byte check already covers most culls. |
| Cached Q12 UVs plus scaled corner offsets | Full-mesh median 1,253.4 ms vs 1,269.4 ms over 16 alternating runs | offset half reverted | The extra 48 bytes per quad offset most of the UV-only win; keep the UV cache alone. |
| SIMD ambient occlusion / vertex creation | Not implemented | rejected by measurement | Sampled shares are 17% and 12.5% of the block loop; gather-based AO is not faster than L1 scalar loads on the reference Zen 2 host. |

### Experimental conclusions

The measurements favored algorithmic changes over wider vectors. The
recommendations at the time were conditional:

- Bulk image SIMD would require a larger cost than the measured assembly and
  downsample stages, which were under 50 ms per render.
- Four-triangle batching would require a copy-free design preserving inlined
  scalar setup; the measured version increased tile time by 33-47%.
- A full six-face cull mask would require a cheaper, potentially vectorized mask
  build; the scalar version added more neighbour work than it saved.

## Litematica parser SIMD investigation (2026-12-08)

The approved measurement plan is `tasks/parser-simd-spec.md`. It evaluated AVX2
for NBT integer-array conversion and packed palette-index validation on an AMD
Ryzen 5 5500 (6 cores / 12 threads). This repository has no Sponge parser, so
no Sponge-format support or Sponge-specific speedup is claimed. The shared NBT
improvement can be reused by a future parser.

Neither explicit SIMD experiment met the retention criterion. The experiment
retained scalar bulk NBT array conversion instead, without the experimental
runtime CPU-feature dispatch or public backend-selection API.

### Measurement contract

The primary metric includes only `LitematicFile::parse_bytes` followed by
`into_scene`. It includes container validation, index validation, statistics,
and Scene construction. Scene hashing and all result checks occur after the
timer stops. Inputs and returned scenes pass through `black_box` inside the
timed path; every iteration compares the resulting hash with the baseline.

The deterministic, uncompressed input is 18,875,220 bytes: 16,777,216 blocks,
5-bit packed indices, a 17-entry palette, and 2,097,152 preview integers. The
benchmark uses three warmups and 15 measured iterations per batch. Six completed
binary pairs run serially with their order alternating. Raw binaries and logs
are under the ignored `out/parser-simd-20261208/` directory.

### Kept scalar change

The retained `IntArray` and `LongArray` implementation validated the payload once, borrowed its contiguous
bytes, and decoded fixed-size chunks via `as_chunks::<4>()` / `as_chunks::<8>()`
into a vector. This removed per-element decoder error paths without weakening
length or resource checks. The compiler already auto-vectorized the scalar loop.

| Full parse + Scene, batch medians | Original | Final scalar |
|---|---:|---:|
| Range over six paired runs | 50.206-53.070 ms | 36.842-39.347 ms |
| Median of batch medians | 51.479 ms | 37.519 ms |

The paired per-round changes are -27.83%, -26.62%, -26.24%, -27.99%, -22.78%, and
-29.60% (mean -26.84%). All six rounds improve. This number applies to the
array-heavy uncompressed benchmark, not to every compressed real fixture.

### Rejected AVX2 attempts

| Attempt | Isolated kernel | Full parse + Scene, six alternating pairs | Verdict |
|---|---|---|---|
| AVX2 byte shuffle for NBT arrays | Scalar/AVX2 medians within about 2-6% | Scalar 36.703-37.474 ms; AVX2 40.802-41.703 ms; mean AVX2 slowdown **11.08%** | Reverted; auto-vectorized scalar is faster and simpler |
| AVX2 packed-index validation | Scalar 15.018 ms; AVX2 15.630 ms for 16.8M 9-bit entries | Scalar 34.943-35.281 ms; AVX2 34.813-35.858 ms; mean change **+0.35%**, no stable win | Reverted; scalar decoding and comparison dominate |

The packed-index candidate was tested across all widths 2-32, crossing-word
entries, scalar tails, first-error ordering, and unsigned 32-bit boundaries.
Those tests supported the experiment; they did not justify retaining neutral
SIMD complexity. Its new `first_invalid` API was removed with the kernel.
Index-validation timing did not include coordinate construction or statistics;
the full-parser comparison covers their actual production cost.

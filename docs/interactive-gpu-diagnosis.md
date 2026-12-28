# Interactive GPU utilization diagnosis

Date: 2026-12-05. Scope: the local `blockscope-view` client and
`PageResidencySession`, including the then-uncommitted RAM geometry path.
The source revision and binary hash were not recorded here.

This historical diagnosis describes the readback-based viewer before GPU
presentation and background preparation. The subsequent implementation is
measured in [interactive latency results](interactive-latency-results.md);
the dependencies below are not a statement of current viewer behavior.

The evaluated renderer used hardware GPU rasterization. Its interactive client
also required CPU work and synchronous transfers before presenting each frame.
Low GPU utilization alone did not identify the limiting stage.

## Confirmed baseline dependencies

| Stage | Baseline behavior | Consequence |
| --- | --- | --- |
| Adapter | `backend::request_adapter` requests high performance, disables forced fallback; `create_device` rejects CPU adapters | The interactive session does not silently rasterize on a software adapter |
| Window | `App::redraw` calls `session.render_frame`, converts RGBA with `pack_xrgb`, then presents with softbuffer | Every displayed frame passes through host memory |
| Readback | `backend::read_back` copies the target to a mapped buffer and blocks in `device.poll(Wait)` | The event loop waits for GPU completion before converting and presenting pixels |
| Pixel conversion | `resolve::resolve` straightens alpha on CPU; the window then composites over black on CPU | Additional CPU processing follows GPU completion |
| Selection | `Selection::compute` performs page visibility, graph traversal and distance ordering on CPU | Changed cropped views can invalidate the selection cache; still views and eligible whole-scene orbits reuse it |
| Resident drawing | `draw_compact_pages` issues draws per page and visible face group, with a dynamic uniform offset per page | Few vertex-buffer bindings do not imply few draw calls or little CPU command encoding |
| Overflow drawing | `StreamBuffer::draw_layer` copies visible records outside the GPU cache into staging uploads each frame | Keeping all geometry in RAM avoids remeshing, but still consumes host-to-device bandwidth |
| Streaming backpressure | `Batch::flush` waits after staging approximately four streaming windows | Large overflow frames contain additional CPU/GPU synchronization points |
| Idle scheduling | The window stops rendering a complete, unchanged view | Low utilization while idle is expected |

At 1280x720 with supersample 1 the color readback payload is 3,686,400 bytes
per frame, about 211 MiB/s at 60 frames/s. That payload alone does not prove
a bandwidth bottleneck: the synchronization and subsequent CPU processing
must be measured separately. Geometry uploads can be much larger.

The measurements below explicitly requested a 512 MiB page cache. At the time
of diagnosis, the local window's default request was `u64::MAX`, clamped by
the working-set policy, fixed allocations, driver headroom and arena limits.
`--budget` could lower the request. The diagnosis did not establish that
removing those bounds would improve performance.

## Diagnostic method

A temporary diagnostic at the local path
`C:/Users/weizh/AppData/Local/Temp/opencode/gpu-pipeline-probe` compared
the same prepared RAM geometry and camera sequence with:

1. `render_frame_no_readback` followed by `wait_for_gpu`.
2. `render_frame` followed by the window's RGBA-to-XRGB calculation.

Each variant warmed five frames and recorded sixty samples. It reported frame
p50/p95, CPU submission time, selection, readback/wait, resolve, pixel packing,
geometry upload bytes and residency/completeness counters. The probe excluded
softbuffer presentation, window compositor timing and input latency.
Submission-plus-wait was wall time, not a GPU timestamp measurement;
`readback_us` also included waiting for rendering to finish.

The first run used the viewer's release build settings and dependency graph.
Subsequent runs used a standalone temporary crate, separate from the viewer's
normal `cargo run` binary. The local diagnostic is not a distributed
reproduction dependency.

## Measurements

GTX 1650 SUPER, hardware adapter confirmed at runtime, 1280x720,
supersample 1, 512 MiB page budget, 26.2 client jar. All geometry was
prepared in RAM before warming the frame loop. These are diagnostic
measurements, not before/after results for an implemented fix.

| Scene and camera | Submit + completion p50 / p95 | Readback + CPU pixels p50 / p95 | Selection p50, without / with readback | Geometry uploads |
| --- | --- | --- | --- | --- |
| 四边形大宗, still | 1.094 / 1.767 ms | 5.986 / 7.024 ms | 0 / 4 us | 0 |
| 四边形大宗, orbit | 0.993 / 1.601 ms | 5.854 / 6.886 ms | 8 / 37 us | 0 |
| 000003, still, run 1 | 11.263 / 13.315 ms | 14.588 / 20.657 ms | 1,321 / 1,147 us | 0 |
| 000003, orbit, run 1 | 5.032 / 7.531 ms | 9.736 / 16.601 ms | 455 / 532 us | 0 |
| 000003, still, run 2 | 4.140 / 5.471 ms | 9.050 / 12.377 ms | 240 / 453 us | 0 |
| 000003, orbit, run 2 | 5.774 / 7.638 ms | 12.226 / 21.807 ms | 587 / 895 us | 0 |

`四边形大宗` had all 24 wanted pages resident, zero missing pages, and
179,429 drawn quads at the last sampled camera. On the orbit with readback,
stage medians were 0.838 ms readback/wait, 1.593 ms alpha resolve and
2.119 ms CPU pixel packing. Stage medians do not sum to the frame median.
Selection and geometry streaming were not the limiting stages here.

`000003` reported 16,384 resident/wanted pages, zero missing pages and
589,824 drawn quads. CPU submission p50 during orbit was 3.489 ms in run 1
and 4.240 ms in run 2, including selection and CPU draw preparation. That
work remains even with no readback. The two runs also show substantial
timing variance, particularly on the initial still camera, so these rows
do not establish a precise expected speedup from GPU presentation. Both
orbit runs show additional wall time with the readback and CPU pixel path.

As a controlled overflow case, the same `000003` probe used an 8 MiB
requested page budget. It retained 4,692 pages on the GPU, drew all 16,384
wanted pages with zero missing pages, and uploaded 15,155,200 bytes
(14.45 MiB) of geometry per frame from RAM. The last camera still drew
589,824 quads. During orbit, submit-plus-completion p50/p95 was
10.403/12.268 ms; readback plus CPU pixels was 15.099/16.348 ms.
The 10.373 ms CPU submission median in this case includes the streaming
path's internal GPU waits; it must not be interpreted as pure CPU compute.
This was a deliberate tiny-cache stress case, not a measurement of the
viewer's default cache request or the main 512 MiB configuration. It showed
that full RAM preparation and zero missing pages did not imply zero per-frame
geometry transfers.

### Repeat against the diagnosis-stage source

The standalone probe was rebuilt offline in release mode against the workspace
source available during this diagnosis, then run twice with the same fixture
and explicit 512 MiB budget. Each row had five warm-up frames and sixty
measured frames; the adapter again reported hardware GTX 1650 SUPER
(`software=false`). No source revision was recorded for these repeats.

| 四边形大宗, orbit | Submit + completion p50 / p95 | Readback + CPU pixels p50 / p95 |
| --- | --- | --- |
| Repeat 1 | 1.021 / 1.471 ms | 5.050 / 5.669 ms |
| Repeat 2 | 1.040 / 1.607 ms | 5.577 / 7.758 ms |

Both runs had all 24 wanted pages resident, zero missing pages, zero geometry
uploads and 179,429 drawn quads at the last sampled camera. With readback,
CPU alpha resolve medians were 1.248 and 1.532 ms, and pixel packing medians
were 2.062 and 2.114 ms. Without readback, CPU submission medians were 0.383
and 0.475 ms, including selection medians of 7 and 10 us. This reproduces
the display-path overhead on this small scene; it does not measure window
presentation, input latency, GPU utilization percentage or the eventual
speedup of a GPU surface implementation.

## Recommendations from the diagnosis

These recommendations record the order proposed at the time, not outstanding
development tasks or present API limitations.

1. Present the color texture through a GPU surface sharing the renderer's
   device; keep readback for screenshots and exports. This removes the
   displayed frame's mandatory GPU-to-CPU round trip.
2. Measure CPU command submission and selection against GPU timestamps on
   `PageResidencySession`. Its statistics at the time defaulted to zero for GPU
   pass timestamps, even though `GpuFrameSession` had timestamp support.
3. On scenes exceeding the cache, record `streamed_geometry_bytes` and
   `cache_upload_bytes` alongside frame time before changing cache policy
   or upload scheduling.
4. Consider batched or indirect draws and GPU culling only when measurement
    shows CPU selection or draw submission is the limiting stage.

The [Choryx source assessment](choryx-interactive-reference.md) identified a
separate baseline loading dependency: RAM geometry preparation ran on the
window event thread, and its 12 ms slice was checked only after an entire page.
Background workers with bounded result delivery provided an architectural
reference for that stage. The reviewed Choryx revision contained no GPU
presentation backend.

The original diagnosis changed no rendering behavior. The subsequent GPU
presentation and background preparation implementation, approved by the
maintainer, is measured in [interactive latency results](interactive-latency-results.md).

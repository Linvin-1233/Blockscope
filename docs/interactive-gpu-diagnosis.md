# Interactive GPU utilization diagnosis

Date: 2026-12-05. Scope: the local `blockscope-view` client and
`PageResidencySession`, including the uncommitted RAM geometry path.

The renderer uses hardware GPU rasterization. The interactive client still
requires CPU work and synchronous transfers before presenting each frame.
Low GPU utilization alone does not identify which stage limits interaction.

## Confirmed dependencies

| Stage | Current behavior | Consequence |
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

The measurements below explicitly request a 512 MiB page cache. The current
local window defaults to the maximum request (`u64::MAX`), then clamps it to
the existing working-set policy, fixed allocations, driver headroom and
arena limits. `--budget` can lower the request. Removing those bounds is not
an established performance fix.

## Diagnostic method

A temporary diagnostic at
`C:/Users/weizh/AppData/Local/Temp/opencode/gpu-pipeline-probe` compares
the same prepared RAM geometry and camera sequence with:

1. `render_frame_no_readback` followed by `wait_for_gpu`.
2. `render_frame` followed by the window's RGBA-to-XRGB calculation.

Each variant warms five frames and records sixty samples. It reports frame
p50/p95, CPU submission time, selection, readback/wait, resolve, pixel
packing, geometry upload bytes, and residency/completeness counters. The
probe excludes softbuffer presentation, window compositor timing and input
latency. Submission-plus-wait is wall time, not a GPU timestamp measurement;
`readback_us` also includes waiting for rendering to finish.

The first run used the viewer's release build settings and dependency graph.
The probe source was then moved into its own temporary crate so the viewer's
normal `cargo run` still selects its original binary.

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

This scene had all 24 wanted pages resident, zero missing pages, and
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
This is deliberately a tiny-cache stress case, not the default viewer's
512 MiB behavior. It verifies that full RAM preparation and zero missing
pages do not imply zero per-frame geometry transfers.

### Repeat against the current source

The standalone probe was rebuilt offline in release mode against the current
workspace source, then run twice with the same fixture and explicit 512 MiB
budget. Each row still has five warm-up frames and sixty measured frames;
the adapter again reported hardware GTX 1650 SUPER (`software=false`).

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

## Follow-up order

1. Present the color texture through a GPU surface sharing the renderer's
   device; keep readback for screenshots and exports. This removes the
   displayed frame's mandatory GPU-to-CPU round trip.
2. Measure CPU command submission and selection against GPU timestamps on
   `PageResidencySession`. Its current statistics default to zero for GPU
   pass timestamps, even though `GpuFrameSession` has timestamp support.
3. On scenes exceeding the cache, record `streamed_geometry_bytes` and
   `cache_upload_bytes` alongside frame time before changing cache policy
   or upload scheduling.
4. Consider batched or indirect draws and GPU culling only when measurement
    shows CPU selection or draw submission is the limiting stage.

The [Choryx source assessment](choryx-interactive-reference.md) identifies a
separate loading-time issue: RAM geometry preparation runs on the window event
thread, and its 12 ms slice is checked only after an entire page. Background
workers with bounded result delivery are a relevant reference for that stage.
Choryx does not provide a GPU presentation backend in the reviewed revision.

The original diagnosis changed no rendering behavior. The subsequent GPU
presentation and background preparation implementation, approved by the
maintainer, is measured in [interactive latency results](interactive-latency-results.md).

# Interactive latency results

Subsequent residency command/upload optimizations and diagnostic GPU queue
timestamps are recorded in [residency frame-time results](residency-framerate-results.md).
The original presentation measurements below retain their CPU wall-time contract.

Initial measurements: 2026-12-05; large-scene extension: 2026-12-06.
Host: Windows 11, Ryzen 5 5500, NVIDIA GTX 1650 SUPER.

This historical report evaluates GPU presentation and background RAM geometry
preparation in the local debug window. Both were additive engine APIs behind
the `gpu` feature and were enabled by default in the evaluated client. The
report does not identify source revisions or binary hashes for the compared
builds; implementation descriptions refer to those builds, not a current
release contract.

## Evaluated implementation

`PageResidencySession::create_presenter` created a `GpuPresenter` using the
session's instance, adapter and device, with explicit adapter/surface
compatibility checks. Normal frames acquired surface capacity before submitting
scene work, then resolved supersamples and composited premultiplied pixels over
black on the GPU. The shader compensated for sRGB attachments to preserve
display RGB. The implementation preferred mailbox over FIFO where supported
and requested maximum frame latency one. Zero dimensions suspended
presentation; outdated surfaces reconfigured, and the client recreated lost
surfaces. PNG capture explicitly read back the current frame.

`start_ram_geometry_background_with_wakeup` started one mesher/encoder worker.
Mesher clones shared immutable palette tables and the scene index; capacity
hints remained independent. Results arrived in deterministic page order
through a queue bounded by both encoded bytes and 256 pages. The client
requested 64 MiB of pending records. Retained, queued and completed in-flight
records shared the RAM geometry budget; transient meshing/encoding scratch was
separate. A page larger than the pending-byte limit failed explicitly.
Cancellation woke a blocked producer; drop did not join on the window thread.
Background preparation required static scene data; borrowed scenes retained
synchronous preparation.

The window consumed ready results for up to 1 ms per redraw, capped cache
promotion at 32 pages with a 2 ms soft time slice, and handled worker wakeups
without waiting for an unfinished page. A single upload or streamed overflow
frame could exceed the slice. Stable, complete views stopped drawing when idle.
Window creation used winit's application lifecycle.

## Display comparison

Release build, 1280x720, supersample one, explicit 512 MiB cache. Each process
settles initial cache loading, warms five frames at yaw 45, then measures 120
frames at `yaw = 45 + 2 * (sample_index % 24)`, elevation 30. `--readback`
selects the old readback/CPU-packing/softbuffer path in the same executable.
Preparation is in the background in both display variants.

The measured interval covers scene render submission through the return of
window presentation, including acquisition waits and CPU pixel work where
applicable. It excludes event-loop idle time, startup, explicit captures and
physical scanout. It is neither GPU timestamp time nor the display refresh rate.

| Scene / run | Readback p50 / p95 | GPU surface p50 / p95 |
| --- | --- | --- |
| 四边形大宗, 1 | 5.806 / 6.545 ms | 1.117 / 1.587 ms |
| 四边形大宗, 2 | 5.775 / 6.754 ms | 1.087 / 1.450 ms |
| 000003 | 11.119 / 15.405 ms | 3.013 / 4.448 ms |

The small scene has all 24 pages resident; `000003` has all 16,384 pages
resident. All sampled rows end with zero missing pages and zero geometry
uploads. The small-scene median falls about 81%, with a gap much larger than
the repeat variance. The larger display comparison is one run per path.

Small-scene surface stage medians in runs 1/2: acquisition 47/46 us, render
submission 654/649 us, blit plus presentation call 335/312 us. Stage medians do
not sum to the frame median. For `000003` they are 50 us, 2,514 us and 324 us.
These are CPU wall intervals; submission can include streaming backpressure
when the cache does not hold the scene. Residency GPU pass timestamps were
not part of this comparison; later queue attribution is reported in
[residency frame-time results](residency-framerate-results.md).

## Loading and synthetic input

Both variants use the GPU surface. A feeder posts an input event every 4 ms
through winit's event proxy while geometry loads. Each handled event updates the
camera. `--sync-geometry` selects the previous 12 ms meshing slice on the window
thread, with its previous uncapped page batch; the normal path uses the worker
and bounded promotions above. Thus this compares complete loading schedulers,
not just moving the same function to another thread.

Dispatch time is event creation to handler entry. The presentation interval is
the latest handled event creation to the next presentation call's return. It
measures coalesced application work and excludes native input delivery and
physical scanout. Event counts differ because loading duration differs.
Loading time starts after session/surface setup and ends at the first complete
RAM view; it includes foreground rendering and result delivery, not file parsing
or session setup. Cache convergence precedes the subsequent steady-state bench.

| 000003, run | Loading | Dispatch p50 / p95 | Event to presentation return p50 / p95 |
| --- | --- | --- | --- |
| Synchronous 1, 440 events | 1,993 ms | 8.596 / 16.617 ms | 19.352 / 21.655 ms |
| Background 1, 366 events | 1,655 ms | 4.033 / 9.833 ms | 9.827 / 14.230 ms |
| Synchronous 2, 437 events | 1,972 ms | 8.518 / 16.414 ms | 19.199 / 21.869 ms |
| Background 2, 362 events | 1,641 ms | 4.101 / 10.078 ms | 10.107 / 14.532 ms |

The scheduling median approximately halves, p95 falls about a third, and this
loading interval falls about 17%. Steady-state surface p50 remains within the
observed range: 3.085/3.123 ms synchronous versus 3.036/3.164 ms background.
Background preparation is not credited with a steady-state rendering speedup.

Queue-capacity evaluation, including rejected configurations:

| Pending page cap, all with a byte bound | Observation | Decision |
| --- | --- | --- |
| 2 | Input stress run reached its 2,000-frame cap with 10,403 pages still missing | Discarded: producer was throttled by foreground drawing |
| 64 | One controlled repeat loaded in 2,323 ms against 2,164 ms synchronous | Discarded: insufficient loading throughput |
| 256, 64 MiB pending bytes | Two final repeats above reduce both loading time and event delay | Kept; byte and count backpressure remain tested |

## Large-scene extension, 2026-12-06

The extended measurements use the same 1280x720, supersample-one, five-warm-up /
120-sample camera sequence. `vss` is the local
`fixtures/private/test-No2/vss.litematic` (1,265,185 bytes), not the much larger
Space Valkyria download discussed in Choryx's README. An independently named
`blockscope-large-probe` binary used the viewer's exact source and release
profile. A separate `vss --zoom 2` viewer remained open, so these measurements
describe that desktop workload rather than an isolated machine. Large-scene
runs were sequential.

The original benchmark waited for cumulative page loads to stop increasing.
That condition prevented sampling when the cache continuously replaced pages:
a default-budget `000001` attempt rendered 991 frames with zero benchmark
samples and was terminated. The extended benchmark instead waited for five
frames without an increase in the resident-page high-water mark, then sampled
the orbit even if replacement continued. Fully resident scenes retained the
same warm-up behavior.

Two unit tests covered replacement progress and initial cache growth; the
replacement test detected the original sampling failure. The independent
probe's four unit tests and strict all-target clippy passed at the time.
This extension changed benchmark sampling, not renderer behavior.

| vss / cache | Readback p50 / p95 | GPU surface p50 / p95 | Residency / geometry traffic |
| --- | --- | --- | --- |
| 512 MiB, repeat 1 | 27.110 / 32.386 ms | 20.787 / 25.485 ms | About 3,100 of 4,894 pages; approximately 13.4 MiB uploaded at the last camera |
| 512 MiB, repeat 2 | 27.377 / 33.015 ms | 20.754 / 24.513 ms | Same incomplete GPU cache, complete image through RAM streaming |
| Default budget | 25.329 / 30.205 ms | 14.084 / 17.171 ms | All 4,894 pages resident, zero uploads |
| Default budget, zoom 2 | 30.382 / 35.708 ms | 17.779 / 19.525 ms | All 4,894 pages resident, zero uploads |

Default geometry budget after the device clamp and stream reservation was
1,449,001,293 bytes (about 1.35 GiB). Prepared RAM geometry was 146,489,140
bytes (139.70 MiB); resident class charges were 198,941,068 bytes (189.72 MiB).
The compact arena had 448 MiB of capacity and fallback arenas 64 MiB. The
default-budget surface run's stage medians were 51 us acquisition, 13,607 us
render submission and 386 us blit/presentation. Its final camera drew 1,695,924
quads, with zero missing pages.

The 512 MiB case cannot be called fully resident merely because its RAM records
fit in that many bytes. An instrumented repeat charged 152,045,084 resident
bytes but allocated 384 MiB of compact capacity plus 64 MiB fallback capacity,
retaining 3,146 pages. The median/p95 submitted geometry payload was
14,077,456 bytes/frame (13.43 MiB). The growth check in `upload_layer` counts
the old buffer during copying, and class-specific arena capacity is not freely
interchangeable. The default budget permits the additional growth and eliminates
the streaming in this scene. These measurements do not justify removing the
growth safety bound.

An initial `000001` input-stress run prepared all 2,744 pages in 58.842 seconds
with about 8.09 GiB of host geometry. Event dispatch p50/p95 was
153.646/399.823 ms. The window exited before emitting a 120-frame benchmark
summary, so this attempt supplies no steady-state frame-time result. A process
snapshot while ready showed zero missing pages and approximately 1,370.5 MiB
uploaded for that frame under a 512 MiB cache. A separate completed run is
used below for its display comparison.

Completed default-budget `000001` comparison, 120 samples per path:

| Path | Frame p50 / p95 | RAM preparation | Final resident / wanted pages | Geometry upload p50 / p95 |
| --- | --- | --- | --- | --- |
| GPU surface | 319.128 / 358.876 ms | 39.812 s | 207 / 2,744 | 1.081 / 1.178 GiB/frame |
| Readback | 337.462 / 403.651 ms | 37.858 s | 206 / 2,744 | 1.063 / 1.132 GiB/frame |

Both runs prepared 8,685,912,372 bytes (8.09 GiB) of RAM geometry and completed
all measured frames with the full RAM backing store; the final missing-page
counter was zero. Effective GPU geometry budget was 1,447,938,925 bytes
(1.348 GiB). The surface run's final resident charge was 831.06 MiB, with
448 MiB compact arena capacity and 624 MiB fallback arena capacity. It drew
21,743,530 quads at the last camera. Readback drew 21,715,735, with a slightly
different resident set and conservative depth-culling work.

Surface stage medians were 51 us acquisition, 318,297 us render submission and
742 us blit/presentation. Most of the measured interval remains inside rendering,
including overflow uploads, depth probes, draw preparation and internal GPU
waits. It cannot be interpreted as pure CPU compute or PCIe link time. The
observed frame median difference is 18.334 ms (5.4%); one pair with different
cache membership does not establish a stable percentage improvement. This
scene still required hundreds of milliseconds per complete frame in this
experiment. The display change alone did not provide low-latency interaction.

The following `vss` loading comparison uses the default budget and the same
synthetic 4 ms input feeder as the earlier loading experiment:

| Preparation / run | Loading | Event dispatch p50 / p95 | Event to presentation return p50 / p95 |
| --- | --- | --- | --- |
| Synchronous 1 | 1,851 ms | 11.307 / 23.633 ms | 24.388 / 31.745 ms |
| Background 1 | 1,212 ms | 5.018 / 21.019 ms | 9.780 / 26.244 ms |
| Synchronous 2 | 1,926 ms | 11.301 / 23.640 ms | 24.127 / 31.590 ms |
| Background 2 | 1,157 ms | 5.106 / 20.145 ms | 9.498 / 25.455 ms |

All four runs ended with 4,894 resident pages and zero missing pages/uploads.
Their subsequent steady-state surface frame medians were 12.922-13.119 ms;
the loading scheduler is not credited with a steady-state rendering speedup.
The event-to-presentation interval uses the latest coalesced event, so it does
not describe every event's waiting time. In particular, the incomplete
`000001` stress run's 153.646/399.823 ms dispatch figures above show substantial
loading-time stalls even though its coalesced event-to-presentation median was
only 18.207 ms. No paired loading-latency speedup is claimed for that scene.

## Recorded verification and reproduction

An on-screen capture after minimize, resize and restore matched the exported
frame composited over black throughout the content. The only 36 differing
pixels were in Windows' rounded bottom corners; the interior had zero RGB
differences. This was a captured-view comparison, not continuous verification
of every displayed frame. The earlier same-camera GPU/readback PNG exports
were byte-identical
(SHA-256 `6532f98350d4047ff10ba23901506816a9563608ea92995a23e7f5b5a6a0a9be`).
Window close completed without a blocked worker. These observations cover only
the tested Windows host; forced device loss and other platform/adapter
combinations were not tested.

The real-GPU shader regression covered RGBA/BGRA, unorm/sRGB, partial alpha,
supersample averaging and physical window scaling. Reversing its sRGB condition
made the test fail (expected channel 64, observed 13); restoring it passed.
Background regressions compared final opaque/glass/water images across cameras,
checked progress and wakeups, and covered RAM failure, callback panic,
byte/count backpressure and cancellation of a full queue. The implementation
retained existing tests.

Validation recorded for the evaluated implementation:

- `cargo test --workspace --features blockscope-cli/gpu,blockscope-cli/diagnostics --offline`:
  1,192 passed, zero failed, 13 existing ignored tests, including the unchanged
  private cost-attribution baseline.
- Strict workspace all-target clippy with the same GPU/diagnostics features.
- Workspace and local-client format checks; local-client tests and strict
  all-target clippy; release build and real-window lifecycle smoke.
- CPU-only render crate check, and GPU render API documentation with warnings
  denied. No GUI dependency was added to the engine.

The diagnostics feature was explicit because a default `cost_attribution`
example feature-gating issue had been recorded at the time. These results do
not establish that the unmodified `cargo xtask check` passed.

The following commands are the original local reproduction record, run from
the repository directory. Their absolute manifest paths identify temporary
clients, not distributed tools or site links; those clients and the private
inputs are required to reproduce the measurements.

```powershell
cargo run --release --manifest-path C:/Users/weizh/AppData/Local/Temp/opencode/blockscope-view/Cargo.toml -- fixtures/private/四边形大宗.litematic fixtures/private/texture/26.2-Fabric.jar --budget 512 --benchmark 120
# Add --readback for the display baseline.
cargo run --release --manifest-path C:/Users/weizh/AppData/Local/Temp/opencode/blockscope-view/Cargo.toml -- fixtures/private/000003.litematic fixtures/private/texture/26.2-Fabric.jar --budget 512 --input-probe --benchmark 120
# Add --sync-geometry for the loading baseline.
# Large scenes use the same source through an independently named executable.
cargo run --release --manifest-path C:/Users/weizh/AppData/Local/Temp/opencode/large-scene-view/Cargo.toml --target-dir C:/Users/weizh/AppData/Local/Temp/opencode/blockscope-view/target -- fixtures/private/000001.litematic fixtures/private/texture/26.2-Fabric.jar --benchmark 120
# Add --readback for comparison. Substitute fixtures/private/test-No2/vss.litematic for vss.
# Omit --budget to use the working-set cap; add --zoom 2 for the cropped view.
```

Private scenes, client jar, screen captures and the local debug client remain
outside release assets. No reference code or assets were copied from Choryx.

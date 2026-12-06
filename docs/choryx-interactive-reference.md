# Choryx reference for interactive latency

Date: 2026-12-05. Reviewed upstream revision:
[`1efd2b2ffddb7c39fd1ebdd5a271fe2c2ed324cf`](https://gitlab.com/rui-hasekura/choryx/-/commit/1efd2b2ffddb7c39fd1ebdd5a271fe2c2ed324cf).

The subsequent GPU presentation and background preparation work is recorded in
[interactive latency results](interactive-latency-results.md).

The user-facing goals are lower frame time and lower input-to-display latency.
GPU utilization percentage is not an acceptance metric. This review inspects
source and architecture; Choryx was not built or benchmarked against Blockscope.

## What the reference provides

Choryx is a C++ schematic parsing, conversion and CPU tessellation library.
The reviewed recursive repository tree contains 411 entries and no GPU renderer,
shader or window presentation implementation. Its README's parsing/unpacking
benchmarks do not establish interactive frame time or input latency.

The useful references are its geometry stream and scheduling:

| Source | Observed behavior | Application to Blockscope |
| --- | --- | --- |
| [`tessellate.h`](https://gitlab.com/rui-hasekura/choryx/-/blob/1efd2b2ffddb7c39fd1ebdd5a271fe2c2ed324cf/choryx/geometry/tessellate.h) | A stream delivers opaque and transparent chunk meshes, origins, geometry IDs and reference placements; default chunk edge is 16 | Keep geometry preparation independent of the active camera; retain both render layers |
| [`tessellate_stream.cc`](https://gitlab.com/rui-hasekura/choryx/-/blob/1efd2b2ffddb7c39fd1ebdd5a271fe2c2ed324cf/choryx/geometry/tessellate_stream.cc) | TBB workers build chunks; the default parallel path delivers through a separate consumer with capacity eight; concurrent callbacks are optional | Produce geometry away from the window event thread and bound pending results |
| [`delivery_lane.h`](https://gitlab.com/rui-hasekura/choryx/-/blob/1efd2b2ffddb7c39fd1ebdd5a271fe2c2ed324cf/choryx/geometry/internal/delivery_lane.h) | Producers wait on a full queue; sink refusal cancels work; shutdown drains and joins the consumer | Apply backpressure to workers while keeping input processing responsive; define cancellation and shutdown explicitly |
| [`chunk_dedup.cc`](https://gitlab.com/rui-hasekura/choryx/-/blob/1efd2b2ffddb7c39fd1ebdd5a271fe2c2ed324cf/choryx/geometry/internal/chunk_dedup.cc) | Fingerprints include palette information, dimensions and a one-block border; the stream emits reference placements for duplicates | Investigate geometry sharing on repetitive scenes only after measuring duplicate rate and validating rendering equivalence |
| `StreamStats` in `tessellate.h` | Reports preparation stages, fingerprint CPU time and delivery callback time separately | Separate preparation, result delivery, upload, command submission and presentation measurements |

These are architectural references, not measured speedups for Blockscope.

## Existing Blockscope behavior

The main display cost remains the synchronous readback and CPU pixel path
documented in [the GPU diagnosis](interactive-gpu-diagnosis.md). Choryx supplies
no surface implementation to adapt for that stage.

The local viewer's `App::redraw` first calls
`prepare_ram_geometry(Duration::from_millis(12))`, then renders and presents.
In `crates/render/src/rasterizer/gpu/residency_ram.rs`, the method builds and
encodes pages on the calling thread and checks elapsed time only after each
completed page. The slice is therefore not a hard deadline. A costly page can
delay the next input event beyond 12 ms. This is a code-level scheduling
dependency; its actual contribution to input latency has not been measured.

Blockscope already has a 16-cube `PageGrid` with a one-block border, prepared
palette tables, camera-independent RAM geometry, and compact GPU records.
Those mechanisms do not need replacement merely because the reference also
uses chunk windows and prepared tables.

## Order of work and verification

1. **GPU presentation.** Present through a surface using the renderer's device
   and an adapter compatible with the window. Keep readback for explicit image
   capture. Verify alpha/background composition, surface format, supersampling,
   surface recovery and existing translucent output. Compare the same warmed
   orbit at the same resolution and budget, reporting CPU submission, GPU time,
   surface acquisition/presentation waits and frame p50/p95 separately. Limit
   queued frames so throughput gains do not add input latency. The existing
   no-readback measurement excludes presentation and is not a promised result.
2. **Background geometry preparation.** Move meshing and encoding off the event
   thread with worker-owned state. Bound pending bytes as well as result count:
   eight complex pages can occupy much more RAM than eight sparse pages. The
   event thread consumes ready results without blocking for unfinished work,
   handles the latest camera state and caps per-frame upload work. Verify
   cancellation under a full queue, RAM accounting including in-flight pages,
   error propagation, partial loading and final geometry parity. Measure input
   event-to-submission p50/p95 while loading, and record total preparation time
   so responsiveness is not bought through an unreported loading regression.
3. **Conditional geometry sharing.** First measure duplicate rate, fingerprint
   cost and potential bytes saved on real builds. A key must represent resolved
   states and neighbors, resource/model selection, lighting, fluids and relevant
   block-entity data. Confirm equality after a hash match. Current compact
   records are page-local, but fallback records include the page offset relative
   to the session origin; direct reuse across placements would draw them at the
   wrong position. Handle placement separately before attempting GPU sharing.
   Sharing storage alone does not reduce draw calls or transformed geometry;
   measure those costs independently. Skip this work if the measured gain is
   within noise.

Input event-to-submission measures application scheduling, not physical
input-to-photon latency. GPU timestamps likewise do not measure compositor or
display delay. Record these distinctions with the results.

Only the reference assessment and follow-up notes changed in this review.
The rendering and window behavior remain as measured in the GPU diagnosis.

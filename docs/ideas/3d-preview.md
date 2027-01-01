# Server-side 3D preview proposal

**Status:** Deferred (2026-11-07). The textured stateless design failed the
latency gate. The assessment recommended color-only blockout as a future
direction; it did not approve or implement a preview protocol.
**Date:** 2026-11-07.
**Decision context:** Direction C from the 2026-11-07 discussion: server-side
preview first, with a headless engine and an upper-layer service that owns the UI.

This document preserves the original proposal and its evaluation. API fields,
capabilities, flags and limits below are proposed contracts, not a statement
of current availability.

## Problem and system boundary

The proposal addressed low-latency camera and keyframe tuning in an upper-layer
service. At the time, the engine accepted full render and video jobs, but the
service had no low-cost way to preview yaw, elevation or a keyframe timeline
before a final render. Full-quality `render` was too slow for drag interaction.
A separate client camera implementation risked diverging from engine framing.

The engine would remain headless. The proposal excluded an engine-owned GUI,
HTTP server and streaming media server.

## Original textured stateless design

The proposed stdio request would return one or more low-resolution PNGs in
`outputDir`, reuse the scene/mesh cache and camera math from `render`, and accept
the same camera and keyframe fields plus a small animation sample count.
The upper service would own the UI and request a preview after drag release
or a keyframe change. Transport would remain stdio, without engine sockets.

Preview would be approximate and capped at 512x512, supersample 1, eight sampled
frames and a fixed wall-time budget. It would not change final render output
or use video encoders. A dedicated worker or supervisor pool would isolate
preview work from final jobs while preserving the one-job-at-a-time worker
invariant. The proposed `hello.preview` capability would advertise support
without a protocol-version bump.

A shared `RenderPreset` v1 would carry camera, keyframes, framing, background
and lighting, without file paths. Preview would echo the effective preset;
`render` and `animate` would accept the same object. This shared representation
was intended to keep UI settings, preview framing and final rendering aligned.
The original design deferred a persistent GPU frame session to phase 2 if
the stateless path missed the latency target.

The design targeted service integration, not the maintainer's own angle-tuning
workflow. A preset-plus-viewer approach would have been cheaper for that
workflow. Direction C was the most expensive of the three discussed options
and depended on demand from service integrators.

## Evaluation outcome (2026-11-07)

The textured stateless path was measured before preview implementation.
For `000002` at 384x384 with a warm cache, p95 was 1.77-1.82 s, about 6x
above the 300 ms gate; `000001` was 10.5 s. Reducing `000002` to 128x128
changed render time by about 5%, indicating that resolution reduction alone
would not meet the gate. The assessment attributed the cost to geometry.
Streaming bounded memory at 216 MB / 545 MB, versus 5.96 GB / 17.5 GB for
full meshes, but was slower at 3.5 s / 13.6 s. The ordinary GPU path was slower
than CPU for these measured sizes.

The textured resident-session estimate also exceeded the budget on the 4 GB
reference card: `000002` required 3.66 GB of resident instance data against a
1.29 GB VRAM budget. That representation would require a larger GPU;
`000001` required more still. This is a result for the evaluated representation,
not a hardware requirement for every later renderer.

Color-only blockout met the warm-cache gate for `000002`: at 384x384, CPU p95
was 234-265 ms with 334 MB peak memory. Its color mesh heap was 182 MiB,
within the 256 MiB cold-mesh budget. `000001` required 6.48 GiB and remained
above that budget, with color-only latency of 4.8-5.0 s. The evaluated built-in
catalog used the magenta fallback for unknown states, including 8.96M blocks
on `000002`; this was a geometry/framing preview, not a color-accurate preview.
A color-only resident session at 256x256 measured about 27 ms/frame with
201.9 MB resident data.

The assessment recommended color-only blockout with a hard color-mesh geometry
budget: admit `000002`-class inputs, reject `000001`-class inputs, and optionally
use a 256x256 resident session for lower latency. Textured preview would remain
an opt-in direction for GPUs with sufficient VRAM; `000001`-class inputs would
remain batch `--draft` work. These were recommendations, not implemented
admission rules.

Measurements are recorded in [preview performance](../performance-preview.md).
The original specification is the repository-local
`tasks/server-preview-spec.md`. The scope and exclusions below retain the
original textured design; the failed latency gate deferred that design.

## Validation status and unresolved assumptions

- **Warm-cache latency: evaluated.** The 384x384, supersample 1 target was p95
  under 300 ms after scene and mesh caching. Textured `000002` measured
  1.77-1.82 s and `000001` 10.5 s. Lower resolution did not resolve the
  geometry-bound cost. Color-only `000002` measured 234-265 ms and met the
  gate; color-only `000001` measured 4.8-5.0 s. Passing one input class did
  not establish a general preview-latency guarantee.
- **Cache and cold-input behavior: unresolved.** The design expected small
  structures to hit the cache after the first preview. Large cold structures
  would stream in the textured design or be rejected by the color-only budget;
  a final render could warm the cache. Acceptance of that slower path or a
  warmed dedicated process was unconfirmed. The proposed validation sequence
  was 20 yaw changes, recording hit rate, stream count and stage times.
- **Sampled stills for rotation speed: unresolved.** The design assumed six to
  eight evenly sampled frames would let integrators assess a turntable. Motion
  playback would add video-preview scope and ffmpeg latency.
- **Upper-layer UI ownership: unresolved.** Integrators would need to build the
  UI, debounce camera changes, retain one in-flight preview, discard stale
  results and throttle requests. The engine would not serve HTTP/WebSocket or
  preempt jobs. The proposal called for confirmation with two or three
  integrators before commitment; that confirmation was not recorded here.
- **Dedicated preview capacity: unresolved.** A separate worker or supervisor
  pool would be required to prevent preview traffic from delaying final renders
  on a one-job-at-a-time worker. Operational acceptance was not recorded.
- **Framing consistency: unresolved.** Sampling and backend could differ from
  final output, but camera framing and keyframe timing would have to match.
  The proposed check compared projected bounds rather than pixels.

## Original proposed scope

Included in the deferred textured design:

- `RenderPreset` v1: schema version, `framing` (`sphereFit`), camera (`yaw`,
  `elevation`), optional keyframes (`time`, `yaw`, `elevation`), duration, fps,
  loop, easing, background and lighting. No input or output paths. `padding`
  was deferred until `render` exposed it.
- Protocol request `type: "preview"` with the same `input` and appearance fields
  as `render`, plus `samples` for animation timelines. Limits: width and height
  at most 512, supersample fixed at 1, samples 1..=8, PNG only.
- Response `kind: "preview"` with `outputs` entries containing `path`, `yaw`,
  `elevation`, `time`, `width` and `height`, plus the effective `preset`, cache
  statistics, stage timings and `backendUsed`.
- `hello.preview` capability object with caps and supported fields, added
  without a protocol-version bump unless the lifecycle changed.
- Warm scene/mesh cache reuse. On a cold miss, full-mesh construction and caching
  only within a server-side budget (`--preview-max-mesh-bytes`, default 256 MiB).
  Above the budget, a static preview would stream on CPU without caching; a
  flipbook would be rejected. Clients could not request `streamMesh` directly.
- A dedicated preview worker or supervisor pool and `--preview-timeout`.
  Preview jobs could not request video encoders.
- CLI smoke path: `blockscope model.litematic --draft`, using the same caps and PNG
  output. The name `preview` would not be reused because it was already an
  alias for terminal rendering.
- Validation of framing equality at the same camera, cache-hit stage times,
  cap rejection, line-size safety and unchanged render/video output.
- Documentation coverage for the engine protocol, service mode, CLI and changelog.

Excluded from that scope:

- Raw or base64 frame streaming over stdio.
- A persistent `GpuFrameSession` preview session.
- An engine-owned HTTP or WebSocket server.
- A desktop viewer binary.
- Video or GIF preview through ffmpeg.
- Multi-angle contact sheets in the initial scope.
- Scene editing, material editing and block picking.

## Exclusion rationale

- **Frame streaming over the line protocol.** The evaluated protocol used
  newline-delimited JSON with a 1 MiB line limit and no defined frame-stream
  backpressure. Files in `outputDir` retained the transport and matched render
  results.
- **Persistent preview sessions in the initial scope.** Sessions would pin a
  worker and require sticky routing, idle timeouts and supervisor changes.
  The original design made them conditional on stateless latency failure.
- **HTTP/WebSocket in the engine.** The deployment model used stdio child
  processes without sockets. The upper service owned transport, authentication
  and rate limiting.
- **A GUI viewer.** A viewer would add a product surface with cross-platform
  packaging and driver support, outside the selected service-integration scope.
- **Video or GIF preview.** The proposal identified ffmpeg startup and encoder
  probing as costs incompatible with the intended sub-second interaction and
  assumed sampled PNGs would suffice. Integrator acceptance was unverified.
- **Full-resolution preview.** A 4K preview would increase latency and could
  evict cache entries needed by final jobs.
- **Priority preemption.** The worker processed one job at a time and could not
  interrupt the rasterizer; the design required a separate preview pool.
- **Client-side camera reimplementation.** Separate camera math could diverge
  from engine framing.

## Unresolved design decisions

- **Request shape:** new `type: "preview"` versus `mode: "preview"` on `render`.
  A new type would simplify caps, metering and routing but add protocol surface.
- **Timeline sampling:** evenly spaced `samples` across `duration` versus
  explicit client-supplied `times`. Explicit times would be more flexible but
  increase request size.
- **Cache isolation:** shared scene/mesh cache versus a smaller preview-only
  cache to limit eviction of final-render entries.
- **Timeout ownership:** supervisor flag, worker flag or both. The supervisor
  owned timeouts and killed workers on expiry in the evaluated design.
- **Multiple angles:** single-camera requests versus several yaws per request.
  Contact sheets would require a separate frame cap.
- **CPU-only deployment:** whether to support it, what minimum latency would be
  acceptable and whether smaller caps would be required.

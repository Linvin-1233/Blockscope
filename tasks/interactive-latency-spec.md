# Spec: Interactive latency

Status: implementation authorized by the maintainer on 2026-12-05 after review
of the two-stage approach in the conversation.

Implementation completed and verified; see `docs/interactive-latency-results.md`.

## Objective and scope

Reduce steady-state frame time by presenting the residency framebuffer through
a GPU surface, then reduce loading-time input stalls by preparing RAM geometry
on a background worker. The client remains the local, unshipped
`C:/Users/weizh/AppData/Local/Temp/opencode/blockscope-view` crate.

The build order is GPU presentation, then background geometry preparation.
Geometry deduplication, GPU culling, indirect draws and service protocol changes
are outside this change. Existing offline rendering and capture APIs remain.

## Contracts

- An additive `GpuPresenter` is created by a residency session with a safe wgpu
  surface target and the physical window dimensions. It retains the window
  through wgpu, shares the session's context, validates adapter compatibility,
  and refuses an incompatible surface explicitly.
- Presentation acquires the surface frame before submitting scene work. It
  returns `None` when suspended, occluded, timed out or being reconfigured.
  Lost surfaces return a structured error so the client can recreate them.
  The client retries transient failures without busy polling.
- GPU composition averages premultiplied supersamples, composites over opaque
  black, and preserves existing display RGB for unorm and sRGB surfaces.
  Physical window scaling maps output pixels consistently. Normal display
  frames do not map or copy the color texture to CPU memory.
- Prefer mailbox presentation where available, otherwise FIFO, with requested
  maximum frame latency one. Handle zero window dimensions without configuring
  a zero-size surface. Readback remains explicit for PNG output.
- Background preparation is opt-in for sessions backed by static scene data.
  A worker owns its mesher and encoding scratch. Results remain in deterministic
  page order, with bounded queue count/bytes and total retained plus pending
  encoded geometry charged against the RAM budget. Transient mesh/encoding
  scratch is separate, as it is on the synchronous path.
- Polling ready geometry never waits for an unfinished page. Cancellation wakes
  producers blocked on queue capacity; errors and worker panics reach the caller.
  Dropping the worker cancels it without joining on the input thread. The worker
  owns everything it needs to finish its current page safely.
- Preserve the synchronous preparation API for benches and borrowed scenes.
  Bound residency loading on the viewer's event thread using the existing
  per-frame page count and upload time slice.

## Structure and style

GPU presentation and its shader live under `crates/render/src/rasterizer/gpu/`.
Background preparation lives beside `residency_ram.rs`; tests cover real GPU
composition and deterministic background preparation. Public exports remain
behind `gpu`, without adding window dependencies to the engine.

Rust follows rustfmt and existing `RenderError` conventions. For example:

```rust,ignore
if let Some(statistics) = presenter.present_frame(&mut session, &options)? {
    update_title(&statistics);
}
```

## Verification

- GPU tests cover premultiplied composition, channel order, sRGB conversion,
  supersample resolve and physical output scaling using real GPU readback.
- Background tests cover final image parity, deterministic progress, queue
  backpressure/cancellation and insufficient RAM errors. Existing residency
  opaque/translucent and camera regressions must pass.
- Build and smoke the local window with the supplied jar and small fixture;
  verify screenshot parity and continued loading without user input.
- Measure fixed-camera/orbit frame p50/p95 and event-to-submission scheduling
  while loading. Report acquisition/presentation waits separately from GPU
  completion; do not claim physical input-to-photon latency.

Commands:

```text
cargo test -p blockscope-render --features gpu
cargo test -p blockscope-mesh
cargo clippy --workspace --all-targets --features blockscope-cli/gpu,blockscope-cli/diagnostics -- -D warnings
cargo fmt --all --check
cargo test --workspace --features blockscope-cli/gpu,blockscope-cli/diagnostics
cargo run --release --manifest-path C:/Users/weizh/AppData/Local/Temp/opencode/blockscope-view/Cargo.toml -- fixtures/private/四边形大宗.litematic fixtures/private/texture/26.2-Fabric.jar --frames 100
```

## Boundaries and acceptance

Always preserve prior uncommitted work, test the production shader and render
paths, retain image export behavior and document measurement limits. Do not
copy reference assets, change public service protocols or add GUI dependencies
to CPU builds. Further product UI work requires a separate request.

Accept when normal window frames use GPU presentation, background preparation
does not mesh on the event thread, images remain correct, the focused and
workspace gates pass, and before/after measurements are recorded. No fixed
speedup or GPU utilization percentage is promised.

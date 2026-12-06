# Plan: Interactive latency

Status: complete, 2026-12-05. Validation and measurements:
`docs/interactive-latency-results.md`.

Authorized scope: `interactive-latency-spec.md`. This scoped plan preserves the
historical parser plan in `tasks/plan.md`. Tasks are tracked in `tasks/todo.md`.

1. GPU resolve shader and context retention. Test actual unorm/sRGB output,
   premultiplied alpha and supersampling before attaching a window.
   Files: GPU backend, targets, presentation module/shader and tests.
2. Surface presenter and client integration. Acquire before render, recover
   transient states, bound queued frames, keep explicit capture. Verify a real
   window and compare the same fixture/camera with the existing readback path.
   Files: presentation module, exports, local client and manifest.
3. Worker preparation. Share immutable mesher tables/index while keeping hints
   local; deliver encoded pages through a bounded, cancellable queue and charge
   both pending and retained records. Verify parity, backpressure and errors.
   Files: mesh builder, RAM preparation and background worker modules/tests.
4. Client scheduling and final validation. Poll without blocking, pace loading
   wakeups, use latest input state and cap cache uploads. Run focused tests,
   workspace gates, real-window captures and latency/performance measurements.
   Files: local client, performance docs, changelogs and task status.

Each step depends on the previous step's passing checks. Geometry sharing is
deferred. Key risks are sRGB double encoding, surface suspension/recovery,
background lifetime/cancellation and unaccounted queue bytes. The spec and tests
make these explicit. Window timings include compositor behavior; report them
separately from the existing no-window GPU completion benchmark.

- [x] GPU resolve and context retention verified on hardware.
- [x] Surface presenter integrated and real window recovery/capture checked.
- [x] Background preparation, wakeups, budgets and cancellation verified.
- [x] Fixed-camera performance repeats, synthetic input measurements, workspace
      tests, strict clippy, format, CPU-only and API documentation checks passed.

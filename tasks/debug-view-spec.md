# Spec: Debug View Window

**Status:** draft for review
**Date:** 2026-12-03
**Parent:** none. A diagnostic example, like `page_residency_bench`.

The actual local implementation lives outside git at
`C:/Users/weizh/AppData/Local/Temp/opencode/blockscope-view`. The original
in-repository example proposal below remains historical. On 2026-12-05 the
local window gained automatic redraws while pages load, explicit loading/
ready/budget-limited titles, translucent triangle counts, a settled-frame
`--png PATH`, and `--frames N` (a maximum frame count, with early exit when
loading settles). See `docs/performance-interactive.md` for measured results.

The maintainer authorized the GPU presentation and background preparation
upgrade on 2026-12-05; its current contract supersedes the historical rendering
and engine-boundary proposal below. See `tasks/interactive-latency-spec.md`
and `tasks/interactive-latency-plan.md`.

The local viewer now presents through a GPU surface. Camera-independent RAM
geometry is built on a background worker with bounded result delivery and
event-loop wakeups. The window consumes ready results and caps cache upload
batches; normal display frames do not read color pixels back to the CPU.
`--readback` and `--sync-geometry` retain explicit diagnostic comparisons.
`--benchmark N` times a warmed orbit after cache loading settles;
`--input-probe` measures synthetic event scheduling during loading. Neither
reports physical input-to-photon latency.

Dragging or zooming draws the current camera from prepared geometry. A
completed model stays available across all views. The title reports RAM
preparation, resident GPU pages and per-frame geometry uploads. `--budget MB`
caps the GPU cache and `--ram MB` caps host geometry. Defaults use the adapter
working-set calculation and, on Windows, 75% of available physical RAM at
session start. The older synchronous preparation and still-refinement APIs
continue to serve borrowed scenes and offline benches.

## Objective

Every check on the residency path so far has been a PNG or a JSON row.
There is no way to drag a camera and watch pages arrive. A small
window that opens a litematic, runs a `PageResidencySession`, and shows
its frames with mouse-orbit and wheel-zoom lets a human see whether
the renderer is doing what the numbers say: pages appearing in load
order, edges closing as the budget fills, occlusion hiding interiors
when a camera turns, a still frame costing nothing once loaded.

Who: the maintainer, on the development machine, while working on the
interactive path. Not shipped, not in `serve`, not a product surface.
The feasibility note's "no winit, no GUI viewer" is about the engine;
this is a client of the engine's public API, the same standing as the
bench.

Success looks like: `cargo run --release --features gpu --example view --
<gugong.litematic> <jar>` opens a window within the boot time the bench
already measures (about 31 s on the Forbidden City world, under 1 s on
`四边形大宗`), orbits at interaction rate on `四边形大宗` and `000003`, and
shows in its title bar the same counters the bench prints.

## Scope

- A new example `crates/cli/examples/view.rs`. It is `#[cfg(feature =
  "gpu")]`; without the feature it prints "build with --features gpu"
  like the bench.
- **Rendering path**: `PageResidencySession::render_frame` (which reads
  back) or `render_frame_no_readback` + `readback_frame`. The RGBA goes
  to the window through `soft-buffer`, which wants exactly an RGBA
  buffer and a `raw-window-handle`. No GPU-to-present interop, no
  swapchain of our own: the session already owns a texture and a
  readback buffer, and a debug window can afford the readback.
- **Window**: `winit` with a fixed inner size equal to the session's
  output size, 1280x720 by default and settable by argument. Resize is
  refused by the session, so the window is not resizable; a resize
  request is ignored and the buffer keeps its size.
- **Interaction**: left-drag orbits (yaw from dx, elevation from dy,
  clamped to -89..89 degrees); wheel zooms multiplicatively toward and
  away from 1.0, clamped to 0.1..64; the orbit centre is the scene centre
  unless `--target x,y,z` is given, in which case orbit is around that
  point. Dragging sets `camera_target` and `camera_zoom`, which turns
  auto-fit off and runs the occlusion search; a window opened without
  interaction stays auto-fit until the first drag.
- **HUD in the title bar**: `view | resident {n}/{desired} | missing {m}
  | select {us} | mesh {us} | recomputes {k} | occluded {o}`. Updated
  once per frame from the `RenderStatistics` the session returns.
- **Keys**: `Esc` or close quits. `Space` toggles a pause that keeps
  drawing the last camera (so a still frame's cost can be read off the
  title). `R` resets to auto-fit.
- **Loading**: the first frames load pages in batches of
  `pages_per_frame` (32, as the bench). The window shows whatever is
  resident; nothing is blocked on convergence. A corner that has not
  arrived is a corner that has not arrived, which is the thing to see.
- Dependencies: `winit`, `soft-buffer`, `raw-window-handle` as
  cli-crate dependencies behind the `gpu` feature (optional), so a
  CPU-only build does not pull a windowing stack. Versions pinned in
  `[workspace.dependencies]`.

### Non-goals

- Any UI beyond the title bar. No overlays, no stats panel, no texture
  picker, no page-highlight mode. Each is a later slice if the window
  earns its keep.
- A `serve` protocol message, a subcommand, or a shipped binary.
- 60 fps on the Forbidden City world. The readback is 10 to 15 ms at
  720p and the boot is 31 s on that file; the window is for looking,
  not for judging frame rate (the bench does that with GPU timestamps).
- Resizing, DPI scaling beyond what winit reports, or fullscreen.
- A camera with a free position. The session's camera is orthographic
  and orbit-only, and the window mirrors that rather than inventing a
  second camera model.

## Commands

```bash
cargo build --release -p blockscope-cli --features gpu --example view
cargo run --release -p blockscope-cli --features gpu --example view -- \
  D:/vscodeProj/Blockscope/fixtures/private/四边形大宗.litematic \
  D:/vscodeProj/Blockscope/fixtures/private/texture/26.2-Fabric.jar
cargo run --release -p blockscope-cli --features gpu --example view -- \
  C:/Users/weizh/AppData/Local/Temp/opencode/gugong.litematic \
  D:/vscodeProj/Blockscope/fixtures/private/texture/26.2-Fabric.jar --budget 1024
cargo clippy --workspace --all-targets --features blockscope-render/gpu,blockscope-cli/gpu -- -D warnings
cargo test -p blockscope-cli --features gpu
```

## Project Structure

```
crates/cli/examples/view.rs              the window: event loop, orbit, wheel, title
crates/cli/Cargo.toml                    winit, soft-buffer, raw-window-handle under the gpu feature
Cargo.toml                               pinned in [workspace.dependencies]
docs/performance-interactive.md          a "Looking at it" paragraph pointing at the example
```

## Code Style

Rust, `rustfmt`, 4 spaces, max width 100. `//` comments explain intent.
No emoji. The example stays under 400 lines.

```rust
// Example: one frame of the event loop.
let frame = session.render_frame(&options)?;
window.set_title(&format!(
    "view | resident {}/{} | select {}us | recomputes {}",
    frame.statistics.resident_pages, frame.statistics.total_regions,
    frame.statistics.residency_select_us, frame.statistics.selection_recomputes,
))?;
buffer.resize(size.width, size.height)?;
buffer.render_mut().copy_from_slice_by_lines(&frame.rgba.chunks_exact(stride))?;
buffer.present()?;
```

## Testing Strategy

- The example is not unit tested; it is a diagnostic. Its correctness
  gate is that it compiles under `clippy -D warnings` and that the
  existing GPU suite is unchanged (the engine is not modified).
- A manual checklist, run once and recorded in the PR: opens on
  `四边形大宗` in under a second and orbits without a visible stall; opens
  on `000003` and the title shows resident 4,232/4,232 after a moment;
  opens on the Forbidden City world after its boot and pages arrive in
  batches from the centre out; a still frame reads select 0 us and
  recomputes 1; a drag raises recomputes by one per drag frame and the
  occlusion counter changes on `000003` when turned.
- `cargo build -p blockscope-cli` without the gpu feature still builds
  and does not gain a windowing dependency (checked with `cargo tree`).

## Boundaries

- Always: the engine crate is not modified for the window; the window
  uses the same public API the bench uses; a CPU-only build is
  unaffected.
- Ask first: adding a dependency beyond the three named; changing the
  session's public API to make the window simpler.
- Never: ship the example in a release artifact; put a GUI in the
  `serve` path; let the window's existence become an argument for a
  product viewer.

## Success Criteria

- The window opens and orbits on `四边形大宗` and `000003` with the
  title counters matching what the bench reports for the same camera.
- A still frame shows `select` under 1 ms and `recomputes` holding.
- `cargo build -p blockscope-cli` (no gpu feature) succeeds and `cargo
  tree -p blockscope-cli` lists no windowing crate.
- `cargo clippy --workspace --all-targets --features
  blockscope-render/gpu,blockscope-cli/gpu -- -D warnings` passes with
  the example.

## Open Questions

- `soft-buffer` vs a wgpu surface. `soft-buffer` is a CPU blit of the
  readback, which is the simplest thing and costs one readback per
  frame. A wgpu surface would present the session's texture directly
  with no readback but needs the window's surface texture to share the
  session's adapter, and the session owns its context privately. That
  is an engine change; `soft-buffer` is not. Start with the blit.
- Whether `Space` to pause is worth a key. A still camera already costs
  nothing; the key is for reading the title without the number moving.
  Default: include, it is one line.
- Whether to add a `--frames N` that quits after N frames, for a
  scripted smoke test. Default: not in this slice.

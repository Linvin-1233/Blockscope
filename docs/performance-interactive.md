---
title: "Measuring frame time"
description: "Measure complete frames on a camera path and distinguish CPU submission, GPU work, uploads, and readback."
---

Interactive rendering reuses prepared geometry without reading each frame back to the CPU or encoding a PNG. Complete-frame measurements include submission, uploads, drawing, and GPU completion; stage timings identify their contributions. PNG request measurements use the separate [single-image latency method](/backend-selection).

## Opening a GPU viewer

For a general viewer, preserve block-entity NBT and prepare the scene with the original `MaterialSet`. Sign fonts, entity textures and replacement models need access to those resources. Blocks and supplemental geometry share one depth and blending pipeline.

```rust
let source = NavigationScene::new(&scene, &materials, limits)?;
let mut session = source.open(&camera)?;
let mut presenter = session.create_presenter(window.clone(), width, height)?;
presenter.use_fifo();
session.present(&mut presenter, &camera)?;
```

Check `session.mode()`, `source.content_warnings()` and `source.report()`. `missing_pages` measures residency only. A fully resident scene can still have missing assets or unsupported effects. The GPU traces oblique entity faces alongside blocks. Opening fails if the combined index cannot fit; drawing returns an error if the ray or frame budget is exceeded. Static Glowing outlines lack viewer and team context; the renderer retains the surfaces and reports a diagnostic.

The viewer pauses when padding leaves no drawable area and resumes on resize. It scales frames to fit windows larger than 4096 pixels on either axis. Offscreen output requires valid dimensions and drawable space.

The following low-level interface is for blocks without supplemental geometry. `new_navigation` directs callers to `NavigationScene` when entities or block-entity details need additional resources.

With the `gpu` feature, start `PageResidencySession::warm_up_gpu()` on a worker while decoding the schematic. The session shares that device. Build a `PageMesher` and texture snapshot for the same scene, then open one session per output size:

```rust
let mut session = PageResidencySession::new_navigation(
    mesher, &scene, &camera, Some(snapshot.textures()), 16_384, 1 << 30, 32,
)?;
let cell_size = session.navigation_cell_size();
let stats = session.render_frame_no_readback(&camera)?;
```

`Some(1)` traces individual block models. A larger value is the edge length in blocks of a lower-detail overview used when the model index cannot fit. The overview shows one opaque representative color per occupied cell. `None` selects page rasterization: keep the last complete frame until `missing_pages` reaches zero, or use `refine_preview_frame` for a bounded still. For strict mesh output, open `PageResidencySession::new` instead. Navigation and CPU Exact can differ at transparent surfaces, UV boundaries and silhouettes.

For a window, create the presenter once with `session.create_presenter` and call `presenter.present_frame(&mut session, &camera)` on redraw. Use the same call while moving and after release. No RAM geometry preparation is needed for ray navigation. For a copy of the displayed frame use `session.readback_frame()`; `render_frame` draws the mesh. Reopen when changing output size, supersampling, lighting or scene.

On Windows, set `BLOCKSCOPE_DRAG_DX12=1` before the first GPU call to try Direct3D 12 first. Unset it to use the default adapter selection. This affects the process-wide device. If initialization fails, the renderer retries with the default backends. The fast-start measurements used Microsoft's DXC 1.8.2505.1 in the benchmark directory. A viewer shipping DXC needs the matching runtime libraries and licenses; the library does not install them. Measure the compiler and adapter you ship.

If `VK_LOADER_DEBUG=all` shows long failed `vkEnumeratePhysicalDevices` calls in `vulkan_dzn.dll`, and a native Vulkan driver is available, a launcher can opt out of that translation driver **for its own viewer child**:

```rust
let mut viewer = std::process::Command::new(viewer_path);
if cfg!(windows) && skip_dzn && std::env::var_os("VK_LOADER_DRIVERS_DISABLE").is_none() {
    viewer.env("VK_LOADER_DRIVERS_DISABLE", "dzn_icd*");
}
let child = viewer.spawn()?;
```

Leave `skip_dzn` off by default. This filter could hide the only device on another system. The loader ignores it in high-integrity processes. A launcher should pass the setting before startup; the renderer never modifies process-wide environment variables. Disable diagnostic logging for timing.

## Camera-path measurement

Run these examples from the repository root on a GPU development machine. Supply your own schematic and client jar. Use trusted inputs only: the example relaxes parsing and mesh limits and allows up to 16 GiB for host geometry.

```sh
cargo run --release -p blockscope-cli --features gpu --example residency_profile -- model.litematic client.jar 60 0 512
cargo run --release -p blockscope-cli --features gpu --example residency_profile -- model.litematic client.jar 60 1 512
```

The last three arguments are the sample count, GPU timing switch, and requested geometry cache limit in MiB. Compare frame times using the first run. The second requests GPU timestamps, which add synchronization; use it for diagnosis. Append a PNG filename to save the last frame. Readback and file output happen outside the samples.

The example uses 1280 × 720, 1× sampling, and a spherical fit. It prepares geometry in RAM and holds the camera still until the resident page count goes five frames without a new high. It then discards five warm-up frames. By default, yaw starts at 45°, advances 2° per frame, and repeats every 24 frames. Each frame waits for GPU completion. Missing pages fail the run rather than making an incomplete frame look fast.

## Report fields

Timing fields report the median (`p50`) and 95th percentile (`p95`) in microseconds. For a 60 Hz target, compare `frameUs.p95` with about 16,667 microseconds. The example excludes window events, swapchain presentation, and display latency.

| Field | What it measures |
| --- | --- |
| `frameUs` | Start of rendering through GPU completion, including submission but excluding parsing and geometry preparation |
| `submitUs` | Start of rendering until the submission function returns. This can include waits for the GPU |
| `gpuTimeSource`, `gpuFrameUs` | Check timestamp availability first. The GPU queue interval can include gaps waiting for uploads, not just shader execution |
| `budgetBytes`, `ramBytes` | Effective GPU geometry budget and host geometry usage, not total VRAM or process memory |
| `uploadBytes` | Streamed geometry and cache uploads per frame, not a bus bandwidth measurement |
| `resident`, `missing` | Resident and missing pages on the final frame. A page can stream into a complete frame without staying resident |

`frameUs` includes `submitUs`; adding them would double-count submission. For angle-dependent latency, set `BLOCKSCOPE_RESIDENCY_UPLOADS=1` and correlate yaw with repeated upload bytes and reload counts in `uploadDiagnostics`. Cache comparisons require a fixed camera path and sample count, with one setting changed per comparison.

## Requested and effective cache budgets

`PageResidencySession` starts with the [GPU working budget](/backend-selection). It subtracts fixed costs such as render targets, the readback buffer, and the texture atlas. It also leaves 40% of the working budget for drivers and staging. `budgetBytes` is the smaller of the remaining space and the caller's limit. The cache grows on demand. Session creation fails if the smallest allocation class won't fit.

Three tuning choices came from particular workloads. Changing the card or schematic doesn't recalibrate them:

- The 40% headroom came from testing `000001` on a 4 GB card. It applies to page residency, not as an additional deduction for ordinary PNG rendering.
- The limit of 36,864 compact quads per page per layer came from a 128-page sample of `000001`. Above that cap the layer uses full records for that page rather than dropping geometry.
- The default of 16 depth groups came from a 720p test of `000001`. The renderer skips this occlusion probe below 128 MiB of candidate opaque data. `BLOCKSCOPE_RESIDENCY_DEPTH_BANDS` changes the grouping; `BLOCKSCOPE_RESIDENCY_PROBES=0` disables probes for a comparison. This setting is independent of PNG `--band-rows`.

The example lives in `crates/cli/examples/residency_profile.rs`. Earlier tests cover [geometry and culling](/performance-geometry-history) and [page residency](/performance-interactive-history). See also [window input and presentation](https://github.com/Linvin-1233/Blockscope/blob/main/docs/interactive-latency-results.md) and [complete-frame experiments](https://github.com/Linvin-1233/Blockscope/blob/main/docs/residency-framerate-results.md).

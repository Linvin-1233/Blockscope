---
title: "Measuring frame time"
description: "Measure complete frames on a camera path and distinguish CPU submission, GPU work, uploads, and readback."
---

Interactive rendering reuses prepared geometry without reading each frame back to the CPU or encoding a PNG. Complete-frame measurements include submission, uploads, drawing, and GPU completion; stage timings identify their contributions. PNG request measurements use the separate [single-image latency method](/backend-selection).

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

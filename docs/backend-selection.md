---
title: "Backend selection and timing"
description: "Backend reporting, automatic CPU/GPU selection, timing semantics, and VRAM budget calculation."
---

Automatic backend selection uses a fixed cost model, not measurements of the host. A discrete GPU does not guarantee GPU rendering: for a cold single-view request with at least eight threads, the default policy skips adapter probing and selects the CPU to avoid the estimated GPU initialization cost.

## Backend reporting and timing

```sh
blockscope model.litematic --backend auto --output view.png --json
```

A single-PNG result reports `backendUsed`; each multi-view entry and each `serve` response reports `statistics.backendUsed`. The request's `backend` specifies the selection policy, not the renderer that executed.

Backend comparisons require identical input, assets, and image settings. The GPU command requires a [GPU-enabled build](/deployment) and a working driver.

```sh
blockscope bench model.litematic --backend cpu --threads 4 --iterations 5 --json
blockscope bench model.litematic --backend gpu --threads 4 --iterations 5 --json
```

`bench` parses the scene once (`parseMs`) and prepares materials, bounds and backend once. Each iteration runs the same single-view mesh stream as default `blockscope FILE` and encodes a PNG in memory. `totalMs` sums streamed mesh generation, rendering (`renderMs`) and encoding (`pngMs`) per iteration. It excludes one-time setup, process startup and file output. `meshMs` includes preparation after parsing and median streamed build time, so do not add it to `totalMs`. `mesh` counts the final iteration's geometry; `meshBytes` is zero because no full mesh is retained. Use `peakRssBytes` for process memory where available. `backend` identifies the final iteration’s backend.

For default native full-frame streamed CPU stills, `meshMs` includes one-time preparation. `renderMs` includes indexing, traversal or page projection, statistics and image assembly for each view. For camera-independent non-air counts in `mesh`, see [Mesh geometry](/mesh-geometry).

The first iteration can include GPU initialization. Whole-command `blockscope FILE` timing includes process startup and file output and is the relevant measure for one process per image. Repeated requests require [service latency](/performance-preview) measurements; moving cameras require [frame-time](/performance-interactive) measurements.

## Default selection policy

`--backend auto` chooses between CPU and GPU rasterization. Camera-facing billboards and CPU-only entity texture passes take the CPU path before the cost comparison. For eligible meshes the default policy works as follows:

1. Stay on the CPU for fewer than 10,000 quads or for the cold single-view case above. A complete mesh supplies the count. The streaming CLI estimates it from up to 32 pages.
2. Stay on the CPU if the build lacks GPU support, there is no hardware adapter, single-precision coordinates are unsafe, or estimated memory exceeds the GPU working budget.
3. Choose the GPU only if its predicted time is below 95% of the CPU estimate.

The formulas in `crates/render/src/rasterizer/policy.rs` use microseconds. `Q` counts quads, `P` counts internal pixels per view (width × height × supersampling factor²), and `V` counts views in this decision. The model splits threads evenly across views, rounding down to at least one per view.

```text
T = max(1, floor(threads / V))
CPU = (0.085 × Q + 0.0025 × P) × (12 / T)^0.35 × V
GPU = setup + (0.045 × Q + 0.0001 × P) × V
```

`setup` is 200,000 before GPU context initialization and 3,000 afterward. Streaming multiplies the entire GPU estimate by 1.10. The CPU coefficients come from a 12-thread reference machine. The GPU coefficients are also fixed. Changing cards does not recalibrate them.

The fixed model does not guarantee the faster backend. In a historical measurement at revision `9565785`, a dense scene rendered with two threads at 384 × 384 and 1× sampling took a median of 28.564 seconds with `auto` (GPU) and 22.185 seconds with explicit CPU over three runs each. `tasks/existing-auto-validation-results.md` records that measurement's inputs and conditions; it is not a prediction for other hosts.

## VRAM budget calculation

The working budget is 60% of estimated total VRAM. It is neither a reservation nor a reading of free memory. `crates/render/src/rasterizer/gpu/budget.rs` obtains the total as follows:

- On Windows, DXGI reports dedicated memory. Blockscope matches vendor and device IDs first, then tries the adapter name. It takes the largest value among matching cards.
- On Linux, Blockscope takes the largest readable `/sys/class/drm/*/device/mem_info_vram_total` value. On a multi-GPU host that can be a different card from the one doing the rendering.
- Without a reading, it assumes 2 GiB for discrete cards and 1 GiB for other adapters.

If the estimate is too high, set `BLOCKSCOPE_GPU_VRAM_BYTES` to a positive integer in **bytes** before starting the process. This replaces the total, not the 60% budget. For example, `4294967296` means 4 GiB total and a working budget of about 2.4 GiB. It neither selects an adapter nor makes more memory available.

## Cost diagnostics and DDA

In v0.6.1, `render --auto-policy cost` writes an `auto-decision` line to standard error. The top-level `executed` field identifies the execution path. With `--pixel-budget-mib`, the policy can select banded CPU rendering to fit the pixel buffers. The default remains `--auto-policy existing`; neither policy automatically selects the experimental DDA backend.

In diagnostic schema 2, `dda.reference` describes [a contributor's thin-slab experiment](/performance#hierarchical-dda). It is `null` outside the experiment's conditions. Its estimates and recommendation do not describe your machine or affect the top-level recommendation. Only `--backend dda` runs DDA. See the [CLI reference](/user/cli) for restrictions.

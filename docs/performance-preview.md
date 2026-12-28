---
title: "Service latency and cache hits"
description: "Compare a first request, a cache hit, and a streamed PNG to separate meshing from drawing."
---

Small PNG outputs use the standard `render` request. Cache-hit comparisons require a fixed camera, fixed image settings, and the same service process. Restarting the process clears its in-memory cache.

## Request comparison procedure

```sh
blockscope serve --cache 1 --threads 4
```

After the service emits `hello`, send the following request with absolute paths accessible to the process. The streaming comparison requires a schematic containing ordinary blocks so that both paths render the same content.

```json
{"type":"render","id":"view1","input":{"path":"/data/model.litematic"},"outputDir":"/data/out","views":[45],"width":384,"height":384,"supersample":1,"backend":"cpu","streamMesh":"off"}
```

1. Record `timings.totalMs` from the first `result`. A fresh process has no cached scene, so `cacheHit` should be `false`.
2. Change only `id` to `view2` and send the request again. On a hit, `cacheHit` is `true` and both `parseMs` and `meshMs` are zero. The service reuses the scene and mesh but still renders, encodes, and writes the image.
3. Use `id: view3` and `"streamMesh": "on"`. Streaming draws the mesh as it builds it, bypasses the full-mesh cache, and reports `cacheHit: false`. If your scene needs extra entity or text geometry, keep `"off"` rather than dropping content for the benchmark.

`timings.renderMs` covers drawing. `pngMs` includes encoding and writing the file. `totalMs` measures time inside the service. To include queueing and transport, time the client from submission to the result with the matching `id`. Report first requests, hits, and misses separately, with the sample count and `statistics.backendUsed` for each group. See the [service protocol](/engine-protocol) for the fields.

## Historical study: resolution and request latency

The 2026-11-07 experiment evaluated a target of completing 95% of warm 384 × 384 requests for `000002` within 300 ms. This was an experimental target, not a service guarantee.

The test used a release build of Blockscope 0.4.1 on Windows 11 with a Ryzen 5 5500, 47.9 GB of RAM, and a GTX 1650 SUPER with 4 GB of VRAM. Textured runs used `26.2-Fabric.jar`. The process ran `serve --cache 1 --force-limits` with 12 threads, 1× sampling, 45° yaw, and 30° elevation. Peak working set came from Windows `PeakWorkingSetSize`.

### Cached and streamed meshes

Cold means the first request to a fresh worker. Warm full-mesh runs used 20 requests for the small fixture and `000002`, and 10 for `000001`. Each streaming run used five.

| Case | Cold total | Steady p50 | Steady p95 | Render p50 | PNG p50 | Peak WS |
|---|---:|---:|---:|---:|---:|---:|
| small fixture (textured), warm | 115.0 ms | 13.7 ms | 14.7 ms | 5.0 ms | 7.1 ms | 22.7 MB |
| `000002`, full mesh warm | 3,270.6 ms | 1,602.2 ms | 1,817.0 ms | 1,474.7 ms | 8.6 ms | 5,961 MB |
| `000002`, streamed | 3,900.2 ms | 3,494.5 ms | 3,546.7 ms | 1,655.8 ms | 7.6 ms | 216 MB |
| `000001`, full mesh warm | 14,416.4 ms | 9,390.3 ms | 10,543.4 ms | 9,326.1 ms | 10.0 ms | 17,506 MB |
| `000001`, streamed | 16,027.9 ms | 13,646.7 ms | 13,836.5 ms | 8,617.0 ms | 8.9 ms | 545 MB |

Streaming `000002` cut the peak working set from 5,961 MB to 216 MB at the cost of rebuilding geometry on each request. The small fixture had just 2,079 blocks and 11,478 triangles. The two large scenes reported 39.82 million and 128.63 million triangles respectively.

### Resolution comparison with a cached mesh

This separate run used the warm full mesh of `000002` and five requests per size and backend.

| Size | CPU wall p50/p95 | CPU render p50 | GPU wall p50/p95 | GPU render p50 |
|---:|---:|---:|---:|---:|
| 128x128 | 1,602.9 / 1,804.2 ms | 1,479.4 ms | 2,616.8 / 3,195.3 ms | 2,494.7 ms |
| 192x192 | 1,674.4 / 1,707.5 ms | 1,506.9 ms | 2,765.7 / 2,787.7 ms | 2,607.7 ms |
| 256x256 | 1,650.5 / 1,711.4 ms | 1,523.8 ms | 2,666.9 / 2,757.1 ms | 2,544.9 ms |
| 384x384 | 1,701.1 / 1,769.5 ms | 1,561.9 ms | 2,632.2 / 2,650.9 ms | 2,494.4 ms |

Going from 384 to 128 pixels per side cut the pixel count by a factor of nine but reduced CPU render time by only about 5%. The work was mostly geometry, and the renderer still had to process the same faces.

### Color-only comparison

| Case | Cold total | Warm p50 | Warm p95 | Render p50 | Peak WS |
|---|---:|---:|---:|---:|---:|
| `000002` color, 384x384 | 651-733 ms | 208-213 ms | 234-265 ms (20/20 cache hits) | 80-83 ms | 334 MB |
| `000001` color, 384x384 | 9,554 ms | 4,820-4,986 ms | 4.99 s (3 reps; p95 = max) | 4,756-4,921 ms | not recorded |

The quad count for `000002` dropped from 39.84 million to 2.30 million. The color mesh occupied 182 MiB. Only this warm case met the goal, but 17.7% of visited blocks used the magenta fallback. The image could show framing, not reliable colors. The color mesh for `000001` still held 87.88 million quads in 6.48 GiB. With only three repeats, its p95 was the maximum.

### Resident-session timing scope

The textured `GpuFrameSession` for `000002` failed at creation even at 128 × 128:

`BACKEND_UNAVAILABLE: resident frame session needs 3662199664 bytes, 60% VRAM budget is 1288490188`

That budget was 60% of 2 GiB, not 60% of the physical 4 GB. The resident instance table accounted for most of the cost. This failure does not establish a minimum card size. The textured `000001` case was not attempted; its color-only instance table alone needed about 7.27 GB.

A separate color session at 256 × 256 took 325 ms for 12 frames, about 27 ms per frame, with 201.9 MB resident. A 128 × 128 color `animate` run took 2,989 ms for 60 frames. The 413.5 ms in the [GPU archive](/performance-baselines-history) is also a 12-frame total, not a single request latency.

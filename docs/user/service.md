---
title: "Service Mode"
description: "Run stdio workers and supervisors for isolated image and video jobs."
---

`serve` keeps assets loaded between jobs. `supervise` distributes requests across worker processes. Neither listens on a network port.

After starting the child process, read `hello` from standard output and check `protocolVersion`. Release v0.6.1 uses v5; v0.5.2 used v4. The entity options and `renderReport` described below require v5. Update v4-only clients before upgrading the engine.

Send one JSON object per line to standard input, ending each request with a newline. The examples are formatted across multiple lines for readability; serialize them on one line before sending.

## Worker startup

```bash
blockscope serve --client-jar client.jar --threads 4 --cache 2
```

This command loads `client.jar`, defaults each job to four threads, and keeps at most two parsed scenes/meshes in the cache.

- `--threads`: default thread count for requests that omit `threads`; capped at 256.
- `--cache`: maximum number of parsed scenes/meshes to keep.
- `--cache-bytes`: estimated cache budget in bytes. For a standalone worker, `0` uses half of available memory. The oldest entries are evicted first; one oversized entry may remain. When started by `supervise` without an explicit budget, the supervisor derives it from the per-worker memory ceiling.
- `--greedy-mesh`: merge coplanar unit faces with identical materials and lighting; disabled by default.
- `--ffmpeg`: external ffmpeg executable for MP4/GIF jobs; defaults to `ffmpeg` on `PATH`.
- `--force-limits`: raise resource caps; trusted input only.
- `--ignore-block-entity-nbt`: skip block-entity NBT, including sign text.

The worker prints one `hello` line after materials are ready, then accepts jobs. `hello.backends` lists `cpu`, `auto`, and `gpu` when GPU support is compiled in. A listed `gpu` backend does not establish that usable hardware is present.

## Request example

```json
{
  "type": "render",
  "id": "job-1",
  "input": {
    "path": "/data/model.litematic"
  },
  "views": [45, 225],
  "width": 1024,
  "height": 1024,
  "supersample": 2,
  "outputDir": "/data/out"
}
```

The request writes `job-1-45.png` and `job-1-225.png` in `/data/out`. A single view writes `job-1.png`. Concurrent jobs must use distinct IDs or output directories to avoid overwriting the same file.

`input.path` and `outputDir` must be absolute paths accessible to the service process. The input must be a regular file. An empty `views` array defaults to `[45]`; at most 64 unique angles are accepted. Duplicate parsed angles return `INVALID_RENDER_OPTIONS`.

### Backend selection

`backend` defaults to `auto`, which normally uses the CPU for small scenes. GPU selection requires a usable hardware adapter, compliance with the f32 precision guard and 60% VRAM budget, and a cost-model prediction of lower runtime. `statistics.backendUsed` reports the actual backend.

Use `cpu` for byte comparisons. Content that requires the CPU, such as billboards, selects it even for an explicit `gpu` request. Otherwise, an explicit `gpu` request without usable hardware returns `BACKEND_UNAVAILABLE`.

Under `auto`, a GPU allocation, driver, precision, or VRAM-budget failure falls back to the CPU before output is written. A failure after the first GPU draw is fatal and does not produce a partial PNG.

### Cache and mesh streaming

- `streamMesh: "off"` is the default. It builds a cacheable full mesh. Multiple views render concurrently when a complete mesh is available.
- `streamMesh: "on"` streams a single view in mesh pages and bypasses the scene/mesh cache. It does not accept multiple views.
- `streamMesh: "auto"` streams single-view PNGs and uses a full mesh for multiple views.

`input.hash` is an optional caller-asserted SHA-256 identity. On a cache hit, the worker trusts it and does not read the file. On a miss, the worker recomputes and verifies the digest. `supervise` forwards the hash it computed for routing, so repeated inputs can also use the no-read cache path.

Restart workers after changing assets, models, catalogs, or the binary. Workers do not check for those changes between requests.

### Entities and text

`includeEntities` controls ordinary entities. `includeBlockEntityDetails` controls details such as sign text. Both default to true unless the worker or supervisor starts with `--no-entities` or `--no-block-entity-details`, respectively. The cache keeps each combination separate.

Incompatible streaming requests return `STREAM_MESH_UNSUPPORTED`. Set `streamMesh` to `off` to retain supplemental geometry, or disable the content not required by the job. Base models that extend beyond their blocks remain compatible with streaming and are included in the render bounds.

Successful results include `renderReport` (schema 1) with the effective flags, render bounds, supplemental statistics, diagnostics, and `backendUsed`. Complete fields, results, and error codes are documented in [Engine protocol v5](/engine-protocol).

## Video jobs

Video requests set `format` to `mp4` or `gif` and provide `animation`:

```json
{
  "type": "render",
  "id": "clip-1",
  "input": { "path": "/data/model.litematic" },
  "format": "mp4",
  "background": "#000000",
  "width": 1024,
  "height": 1024,
  "animation": {
    "keyframes": [
      { "time": 0, "yaw": 45, "elevation": 30 },
      { "time": 6, "yaw": 405, "elevation": 30 }
    ],
    "fps": 30,
    "loop": true,
    "easing": "linear"
  },
  "encoder": "auto",
  "quality": "medium",
  "outputDir": "/data/out"
}
```

- Video defaults to an opaque black background. MP4 also requires even dimensions; GIF accepts `transparent`.
- Video jobs take camera angles from keyframes. Omit `views` and `elevation`; omit `streamMesh` or set it to `"off"`.
- `encoder` is `auto` (default), `software`, or a hardware family such as `nvenc`. `auto` probes at the requested size and falls back to `libx264`; explicit hardware requests fail with `ENCODER_UNAVAILABLE`.
- Output is `{id}.mp4` or `{id}.gif`. The result has `kind: "video"` and reports frames, fps, duration, bytes, the encoder actually used, and render/encode timings.
- A missing or too-old ffmpeg appears in `hello.video` with `available: false`; video requests then fail before the input is parsed.

## Supervisor

`supervise` manages a worker pool, queue, timeouts, and memory ceilings. This example starts two workers with four threads each, a per-worker ceiling of 2048 MiB, a 120-second image-job timeout, and a queue of four waiting jobs:

```bash
blockscope supervise \
  --client-jar client.jar \
  --workers 2 \
  --threads 4 \
  --timeout 120 \
  --memory 2048 \
  --queue 4 \
  --cache 2
```

| Option          | Description                                                                                   |
| --------------- | --------------------------------------------------------------------------------------------- |
| `--workers`     | Worker process count, at most 256; `0` uses the `capacity` suggestion                         |
| `--threads`     | Threads per worker; `0` uses the `capacity` suggestion                                        |
| `--timeout`     | Per-image-job timeout in seconds; `0` disables                                                |
| `--video-timeout` | Per-video-job timeout in seconds; default 600; `0` disables                                 |
| `--ffmpeg`      | External ffmpeg executable passed to every worker                                             |
| `--memory`      | Per-worker memory ceiling in MiB; `0` derives it from capacity                                |
| `--queue`       | Queue length; `0` uses `workers * 2`                                                          |
| `--cache`       | Maximum cached scenes/meshes per worker                                                       |
| `--cache-bytes` | Estimated cache budget per worker in bytes; `0` derives half of the per-worker memory ceiling |
| `--greedy-mesh` | Enable greedy mesh merging in every worker; disabled by default                               |

On shutdown or stdin EOF, queued and hashing requests receive `SHUTDOWN`;
active jobs have 10 seconds to finish. Each accepted request receives one result
before `bye`. Unrepresentable memory or timeout values are rejected before
workers start.

## Security boundary

`serve` and `supervise` require trusted callers. Input paths, output directories, and resource-pack paths are controlled by the caller. Do not expose the stdio service directly to untrusted network clients.

## Related documentation

- [Engine protocol v5](/engine-protocol)
- [Docker](/user/docker)
- [Troubleshooting](/user/troubleshooting)
- [中文](/zh/user/service)

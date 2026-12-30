---
title: "Engine Protocol (v6)"
description: "Standard-I/O protocol for serve and supervise: handshake, request fields, output files, caching, retries, and shutdown."
---

This reference describes **protocol v6**. Releases v0.6.0 and v0.6.1 used v5; v0.5.2 used v4. Check `hello.protocolVersion` before submitting work; `engineVersion` does not identify the protocol version. The PNG default changed from `off` to `auto` in v6; video is unchanged. A v5-only client must reject v6 until updated. Send `"streamMesh": "off"` explicitly to keep v5’s default PNG behavior.

Each `render` request produces one `result`, including requests for multiple views of a `.litematic` file. The engine writes output files to disk; pipes carry JSON messages, not file contents. `blockscope serve` executes jobs sequentially. `blockscope supervise` adds queuing, parallel workers, and deadlines. Startup examples are in the [service guide](/user/service).

## Connection and `hello` handshake

Attach separate pipes for stdin, stdout, and stderr. Read and write UTF-8 without a BOM, bypassing the console code page on Windows. Send **one JSON object per line**, append `\n`, and flush. Readers also accept `\r\n`. Keep reading protocol messages from stdout and collect diagnostics separately from stderr.

- Each **request** line can occupy at most 1 MiB (1,048,576 bytes), including the terminator. Leave room for `supervise` to add a hash when forwarding a request. Do not impose the request limit on results.
- Blank lines get no reply. Readers discard overlong lines through the next newline. Overlong lines, invalid UTF-8, malformed JSON, and unknown message types return `INVALID_REQUEST` without ending the session.
- `serve` sends one `hello` after initializing materials and checking video support. `supervise` starts its `serve` children in sequence, waits up to 30 seconds for each child's `hello`, and validates each one before sending its own. It rejects a v5 worker handshake with `PROTOCOL_MISMATCH`. If the process exits before the handshake, check its exit status and stderr for errors such as a resource pack that failed to open or `PROTOCOL_MISMATCH`. There is no job result to wait for.

This excerpt shows the two fields a v6 client must check:

```json
{"type":"hello","protocolVersion":6}
```

Requests carry no protocol version. A v6-only client should stop if the version differs. Adding optional request fields or response fields does not require a version bump. Readers should tolerate extra fields. Removing or renaming fields or changing default semantics requires a new protocol version.

| `hello` fields | Interpretation |
| --- | --- |
| `engineVersion`, `platform`, `cores`, `memoryLimitBytes`, `memoryAvailableBytes` | Version, platform, and capacity at startup. `cores` is the available parallelism, not a physical core count. |
| `backends`, `video` | `cpu` and `auto` are always listed. `gpu` indicates a GPU-enabled build, not a usable device. See below for video capabilities. |
| `defaultTier`, `defaultLod`, `suggestedMaxQuads`, `cacheBytes` | `defaultTier` recommends `width`, `height`, and `supersample`; it does not set request defaults. `defaultLod` is 1. The quad count is a budget suggestion, not a guaranteed capacity. `cacheBytes` is per worker. |
| `serve` only: `suggestedWorkers`, `suggestedThreads`, `cpuQuota` | Suggested pool settings. `cpuQuota` is in CPU units or `null` when unknown or unlimited. `blockscope capacity --json` reports `cpuQuotaMilli` in thousandths of a CPU. |
| `supervise` only: `workers`, `threadsPerWorker`, `queueLimit`, `cacheEntries`, `memoryLimitPerWorkerBytes`, `timeoutSeconds`, `videoTimeoutSeconds` | Active pool settings. Disabled deadlines and an unset per-worker memory ceiling appear as `null`. |

## `render` request

Substitute a readable file and writable directory on the engine host. On Windows, use a path such as `C:/data/model.litematic` or escape backslashes as `\\` in JSON.

```json
{"type":"render","id":"pair","input":{"path":"/data/model.litematic"},"views":[45,225],"width":512,"height":512,"supersample":1,"backend":"cpu","outputDir":"/jobs/pair"}
```

### Paths and permissions

Set `type` to `render`. The strings `id`, `input.path`, and `outputDir` are required. An `id` must contain 1–64 ASCII characters from `[A-Za-z0-9_-]`. Allocate a separate ID and output directory for each job. The engine does not deduplicate jobs and can overwrite existing files.

Both paths must be absolute. When read, the input must be a regular file, at most 64 MiB by default. The worker can create `outputDir` even if later validation fails. Optional `input.hash` is the full SHA-256 of the raw file bytes, expressed as 64 case-insensitive hexadecimal digits. Omit it if unknown; do not send an empty string.

**Absolute paths do not provide a sandbox.** The process reads and writes with its own permissions. For external uploads, let a trusted service assign paths, control directories and links, validate options, and decide whether to supply a hash. Do not forward external requests verbatim: the supervisor may read an input before the worker validates the request, and cache hits can bypass file reads. Isolate processes and caches across trust boundaries. Error messages may expose local paths.

### Image and shared options

| Field | Default | Values and behavior |
| --- | --- | --- |
| `format` | `png` | `png`, `mp4`, or `gif`, ASCII case-insensitive. |
| `views` | `[45]` | For PNG, omitting the field or sending `[]` selects the default. Up to 64 finite yaw angles from 0° through 360°, unique after conversion to `f32`. |
| `elevation` | `30` | Elevation shared by all PNG views, −89.9° through 89.9°. |
| `width`, `height` | `1024` each | Integer pixels. Fixed padding of 16 pixels on each side requires both dimensions to exceed 32. Neither may exceed 4096. |
| `supersample` | `2` | Integer 1–4. Scales both dimensions. |
| `lighting`, `textureFilter` | `simple-ao-v1`, `nearest` | Alternatives are `flat-v1` for lighting and `linear` for texture filtering. |
| `background` | `transparent` for PNG, `#000000` for video | `transparent`, `#RRGGBB`, or `#RRGGBBAA`. MP4 does not retain alpha. |
| `threads` | Worker setting | Integer 0–256. Explicit `0` selects available parallelism rather than inheriting the pool's thread count. |
| `backend` | `auto` | `cpu`, `gpu`, or `auto`. Choose `cpu` for byte comparisons of PNGs. |
| `streamMesh` | `auto` | For PNG, `auto` and `on` stream every view. `off` builds a cacheable full mesh. For video, omit the field or set it to `off`. |
| `includeEntities`, `includeBlockEntityDetails` | Inherit independently | Booleans, both `true` by default. `--no-entities` and `--no-block-entity-details` change the respective defaults. Requests can override them. |

For each view or frame, the default limits are `width × height ≤ 16,777,216` and `width × height × supersample² ≤ 33,554,432`. For example, 4096 × 4096 fits at 1× sampling but returns `OUTPUT_TOO_LARGE` at 2×.

The content switches are independent. Hiding ordinary entities and attachments does not hide sign text. Hiding block-entity details leaves the base models intact. A request cannot restore NBT skipped at startup with `--ignore-block-entity-nbt`. The report records `BLOCK_ENTITY_NBT_IGNORED` if the request asks for those details.

Mesh streaming changes internal processing; each view still produces a complete PNG. Streaming includes supplemental geometry and expands the camera bounds for overhanging models. The engine chooses the backend before drawing and never retries with a full mesh.

For PNG, `auto` considers the device, coordinate precision, VRAM budget, mesh size, internal pixels, threads, and view count. The [rendering policy](/rendering) is not a protocol guarantee. Billboards, special entity texture passes, and projected portal effects in builds without GPU support can select the CPU even for explicit `gpu` requests. Otherwise, an unusable GPU generally returns `BACKEND_UNAVAILABLE` when explicitly requested.

### Video capability and request fields

Check `hello.video` first. At startup, the process checks `--ffmpeg PATH` or `ffmpeg` on `PATH`. `supervise` passes the configured path to each worker. Requests cannot change the executable. If discovery fails, for example because ffmpeg is missing, unrecognized, or older than 4.4, `available` is `false`, `reason` explains why, `formats` and `encoders` are empty, and `ffmpegVersion` is `null`. PNG remains available.

This request moves the camera from 45° to 405° over two seconds, sampling 20 frames. The last sample is at 1.9 seconds so the loop does not repeat the starting pose.

```json
{"type":"render","id":"orbit","input":{"path":"/data/model.litematic"},"format":"mp4","width":512,"height":512,"supersample":1,"animation":{"keyframes":[{"time":0,"yaw":45,"elevation":30},{"time":2,"yaw":405,"elevation":30}],"fps":10},"outputDir":"/jobs/orbit"}
```

MP4 and GIF require `animation`. Omit `views` and top-level `elevation`, and omit `streamMesh` or set it to `off`. PNG rejects `animation`, `encoder`, and `quality`.

| Field | Constraints |
| --- | --- |
| `animation.keyframes` | 1–64 `{time,yaw,elevation}` objects. Times in seconds must be nonnegative and strictly increasing. Yaw must be finite and interpolates without wrapping. Elevation has the same range as for PNG. Outside the keyframe interval, the camera holds the first or last pose. |
| `animation.duration` | Defaults to the last keyframe time. Must be positive and cover the last keyframe. Supply a duration for a single keyframe at time 0. |
| `animation.fps`, `animation.loop` | Integer frame rate 1–60, default 30 for MP4 and 15 for GIF. `loop` defaults to `true`. |
| `animation.easing` | Defaults to `linear`. `smooth` maps normalized progress `t` within each segment to `t²(3−2t)`. |
| Top-level `encoder`, `quality` | Encoder defaults to `auto`. Quality is `low`, `medium` (default), or `high`. The encoder is independent of the rendering `backend`. |

Frame `i` samples `i / fps` seconds, starting at 0. A loop has `floor(duration × fps)` frames and needs at least two. A non-looping clip adds one frame. The default limits are 60 seconds and 1,800 frames, reported as `video.maxDurationSeconds` and `video.maxFrames`. A 60-second non-looping clip at 30 fps therefore exceeds the limit with 1,801 frames.

- **MP4:** Both dimensions must be even. Use an opaque background; `transparent` is rejected. `video.encoders` lists `auto`, `software`, and hardware options compiled into ffmpeg from `nvenc`, `qsv`, `amf`, `videotoolbox`, and `vaapi`. With `hardwareProbe` set to `lazy`, `auto` probes hardware at the output size, caches the outcome per process and size, and selects `libx264` if none works. An unavailable explicit hardware choice returns `ENCODER_UNAVAILABLE` rather than switching encoders. `loop` controls sampling, not MP4 player behavior.
- **GIF:** Supports `transparent` and accepts only `auto` or `software`, both resolving to `gif`. The temporary RGBA file in the output directory needs `width × height × 4 × frames` bytes, capped at 4 GiB. Allow additional space for the palette and final output.

Only camera animation is supported. There is no scene animation, audio, subtitle, or overlay track.

## Admission, caching, and resource limits

`serve` processes lines sequentially, one job at a time. `supervise` accepts the same requests, runs one job per worker at a time, and can return results out of order. There is no separate acceptance acknowledgment, batch message, or per-job cancellation message.

1. **Admission.** `--workers` and `--threads` default to `0`, using capacity suggestions. Explicit values are capped at 256 each. The supervisor warns if their product exceeds `cores`. With `--queue 0`, `queueLimit = 2 × workers`. When hashing, queued, and running jobs together reach `workers + queueLimit`, the next request gets `BUSY` without a file read.
2. **Routing.** If `input.hash` is absent, a separate supervisor thread reads the file with a 64 MiB cap and inserts the hash on success. If hashing fails, the worker handles the request. An idle worker prefers queued inputs it handled previously. This does not guarantee a cache hit or strict arrival order.
3. **Cache lookup.** Parsed scenes and optional full meshes are keyed by the input hash and both effective content flags. Workers trust a supplied hash: a hit bypasses the file read and can succeed even if the path no longer exists. On a miss, the worker reads the file and returns `INPUT_HASH_MISMATCH` if the digest differs. Direct `serve` requests without a hash read the file before lookup. Streamed PNG jobs can reuse the parsed scene; they rebuild geometry for each view and skip the full-mesh cache. Keep inputs stable during jobs and restart the pool after changing packs, jars, models, or binaries.
4. **Execution.** Each attempt gets its own deadline starting at dispatch, excluding routing and queue time. `--timeout` defaults to 60 seconds. MP4 and GIF use `--video-timeout` instead, default 600 seconds. Set either to `0` to disable that supervisor deadline. There is no request-level `timeoutMs`. For an end-to-end deadline, account for queuing, restarts, and retries on the client.

`--memory` sets the per-worker ceiling in MiB. At the default `0`, divide available bytes by the worker count using integer division, then take `max(256 MiB, floor(share × 0.85))`. Zero available bytes disables the automatic ceiling. About every 500 ms, the supervisor samples busy workers' resident memory: `VmRSS` on Linux, working set on Windows, and `pti_resident_size` on macOS. Without a sample it cannot detect an overrun. This is not hard isolation and does not include separate ffmpeg processes or VRAM.

`--cache` defaults to one entry per worker; `0` disables it. With `--cache-bytes 0`, the pool normally assigns half the per-worker memory ceiling. Without a ceiling it delegates to `serve`, which uses half the available memory or no byte limit if unknown. This is an estimated eviction budget. With caching enabled, the newest entry is retained even if it alone exceeds the budget.

Both commands accept `--force-limits` and warn on stderr. It relaxes selected parser, scene, mesh, pixel, duration, and frame limits. It does not change request line length, the 4096 dimension cap, the sampling factor range, or the GIF temporary file cap. Reserve it for trusted offline work.

## `result` response

Match by `id`, then inspect `ok`. This **excerpt** of a successful `pair` result omits hashes, measurements, statistics, and the report:

```json
{"type":"result","id":"pair","ok":true,"outputs":[{"kind":"image","path":"/jobs/pair/pair-45.png","yaw":45,"width":512,"height":512},{"kind":"image","path":"/jobs/pair/pair-225.png","yaw":225,"width":512,"height":512}]}
```

- Every `outputs` entry carries `kind`, `path`, `width`, `height`, `bytes`, and `renderMs`. Use the returned path rather than formatting angles yourself.
- PNG entries follow `views` order and add `yaw` and `pngMs`. The filename is `{id}.png` for one view or `{id}-{yaw}.png` for multiple views.
- Video returns one `kind: "video"` entry named `{id}.mp4` or `{id}.gif`. It adds `format`, `frames`, `fps`, `durationSeconds`, `looped`, `easing`, `encoder`, and `encodeMs`. `encoder` names the ffmpeg encoder that ran. Do not use byte equality of video files to judge rendering correctness.

| Success field | What to check |
| --- | --- |
| `inputHash`, `sceneHash`, `cacheHit` | Raw file hash, parsed scene hash, and whether the parsed scene was reused. The scene hash is not an output hash. A hit sets `parseMs` to 0. `meshMs` is 0 only when the complete mesh is also reused. |
| `timings` | `parseMs`, `meshMs`, `renderMs`, `pngMs` or `encodeMs`, and `totalMs`, all in milliseconds. `totalMs` covers this worker attempt, not supervisor waiting or earlier attempts. Streamed PNG views run sequentially. Full-mesh views may run in parallel, so per-image times need not sum to elapsed time. For streamed CPU views, `meshMs` is the wall time outside the exclusive draw sections, so it includes meshing and any speculative projection overlapping it; `renderMs` is that exclusive draw time, plus renderer setup and finish. The diagnostic `project` breakdown counts every projection attempt, including speculative work discarded when batches merge, so breakdown stages must not be added to `meshMs`/`renderMs` or to each other as if disjoint. |
| `statistics` | `triangles`, `culledBackfaces`, `textures`, and `backendUsed`. Statistics refer to the last PNG view or first video frame, not a sum across the job. |
| `renderReport` | A report with `schemaVersion: 1`, separate from the parser manifest. `content` gives effective flags, `renderBounds` uses `min` and `maxExclusive`, `entities` counts supplemental geometry, and `backendUsed` identifies the actual renderer. |
| `renderReport.resources`, `renderReport.diagnostics` | The former contains `materials`, `entities`, `items`, `text`, and `missingTexturePaths`. The latter is an ordered diagnostic list. A successful job may still have missing resources or skipped content. |

## Failures and retries

A request using `views: [45,45]` fails option validation before scene parsing:

```json
{"type":"result","id":"pair","ok":false,"error":{"code":"INVALID_RENDER_OPTIONS","message":"INVALID_RENDER_OPTIONS: duplicate view angle '45'","retryable":false}}
```

Branch on `error.code`; keep `message` for diagnostics. If the request cannot be decoded, `id` may be an empty string even when the JSON contained an ID. Do not assign such a response to the oldest pending job.

**Automatic retries and `retryable` are different.** During normal operation, worker exit mid-job, timeout, and memory overrun share one supervisor retry. The supervisor reaps and replaces the worker and puts the job back at the front of the queue. A second such failure returns `INTERNAL_ERROR`, `TIMEOUT`, or `MEMORY_LIMIT` according to the last cause. The supervisor forwards worker error results unchanged, without automatically retrying even when `retryable` is `true`. Standalone `serve` has no supervisor retry.

| Codes | `retryable` | Client action |
| --- | --- | --- |
| `BUSY`, `SHUTDOWN` | `true` | Back off for `BUSY`. For `SHUTDOWN`, submit to a ready process. |
| `TIMEOUT`, `MEMORY_LIMIT` | `true` | Reduce views, dimensions, or supersampling. Check deadlines, concurrency, and memory budgets. |
| `IO_ERROR`, `TEMP_STORAGE_FAILED`, `VIDEO_TEMP_FAILED` | `true` | Check paths, permissions, free space, translucent spill storage, and video file replacement. |
| `PNG_ENCODE_FAILED`, `FFMPEG_FAILED`, `INTERNAL_ERROR` | `true` | Keep diagnostics and bound retries. Record the version and a sanitized request for persistent failures. |
| `INVALID_REQUEST`, `INVALID_RENDER_OPTIONS`, `ANIMATION_INVALID` | `false` | Check message shape, ID, paths, and format; rendering options and incompatible fields; or timeline, video dimensions, and background, respectively. |
| `INPUT_HASH_MISMATCH`, `INPUT_TOO_LARGE`, `OUTPUT_TOO_LARGE`, `VIDEO_TOO_LARGE` | `false` | Check the raw bytes and digest, or reduce input size, internal pixels, or GIF frame storage. |
| `INVALID_NBT`, `INVALID_LITEMATIC`, `UNSUPPORTED_LITEMATIC_VERSION`, `RESOURCE_LIMIT`, and others | `false` | Check [file structure and parsing limits](/litematic-format). The parser also returns specific codes such as `INVALID_PALETTE`, `INVALID_REGION_BOUNDS`, and `BLOCK_STATE_DATA_LENGTH_MISMATCH`. |
| `MESH_LIMIT_EXCEEDED`, `PAGE_LIMIT_EXCEEDED`, `COORDINATE_OVERFLOW`, `INVALID_MESH_OPTIONS` | `false` | Check scene bounds, mesh budgets, and build options. |
| `TRANSLUCENT_BUDGET_EXCEEDED` | `false` | Check translucent geometry volume and platform support for spill storage. |
| `BACKEND_UNAVAILABLE`, `GPU_RENDER_FAILED` | `false` | Distinguish device availability from draw failure. Check the build, drivers, precision, and VRAM, or select `cpu`. |
| `FFMPEG_NOT_FOUND`, `FFMPEG_VERSION_UNSUPPORTED`, `ENCODER_UNAVAILABLE` | `false` | Check the ffmpeg path, version, encoder, and device support at the requested size. |

`retryable` is advice, not a guarantee of no side effects. The service stages PNGs until all views finish. Final files are replaced one at a time, so a failure during replacement can leave some files published. Video uses temporary files, but if a rename fails, replacement can remove the destination before trying again. Publish files only after success. If the connection breaks without a result, the job's outcome is unknown. Use a fresh output directory for a client retry.

## Shutdown and integration validation

Clients that require every job result must wait for all results before sending `{"type":"shutdown"}` or closing stdin, then continue reading until `{"type":"bye"}`. Closing a supervisor's stdin immediately after submitting jobs initiates shutdown rather than draining the queue.

- `serve` processes lines in order through shutdown or EOF, emits `bye`, and exits normally.
- `supervise` immediately answers hashing and queued requests with `SHUTDOWN`. Active jobs get a 10-second grace period. If a worker exits without delivering a result or the grace period expires, outstanding work also gets `SHUTDOWN`. During orderly shutdown, each accepted job receives exactly one terminal result before `bye`.

To check an integration, run `pair` on a fresh `serve` with default caching. Repeat with a new ID and output directory. Verify output order, `cacheHit` on the second request, and zero parse time. Repeat with `off` separately to exercise complete-mesh cache hits. Then send the duplicate-angle request and confirm that the session closes normally after the error. See `crates/cli/tests/serve.rs`, `serve_video.rs`, and `supervise.rs` for protocol cases and `crates/cli/src/supervise/tests.rs` for shutdown ordering.

---
title: "引擎协议（v5）"
description: "v5 标准输入输出协议、渲染 DTO、错误码及跨平台监督进程契约。"
---

这是上层服务/监督进程与独立渲染进程之间的通信协议。目标是在 Linux 和 Windows 上使用行为一致的单一传输方式，每个进程同一时间只处理一个任务。

**状态：** 已在 `blockscope serve` 和 `blockscope supervise` 中实现（协议 v5）。

## 传输

- 通过工作进程的标准输入和标准输出传输以换行分隔的 JSON。
- 每行一个 UTF-8 JSON 对象，以单个 `\n` 结尾。读取端必须接受 `\r\n`，但写入端只输出 `\n`。
- 每行（包括终止符）限制为 1 MiB。行过长或 UTF-8 无效时返回 `INVALID_REQUEST`；工作进程/监督进程继续运行。
- 不使用 BOM，不进行美化排版，不允许多行对象。
- `stdout` 只承载协议消息。日志和诊断信息写入 `stderr`。
- 标准输入按原始字节读取并以 UTF-8 解码；不要通过控制台代码页处理。
- v5 不使用套接字。stdio 在所有受支持平台上保持一致，不需要分配端口、设置防火墙规则或指定命名管道路径。

## 生命周期

```text
supervisor                          worker
    | ---- spawn (client jar, dirs) ---> |
    | <--- hello ----------------------- |
    | ---- render ----------------------> |
    | <--- result ----------------------- |
    | ---- render ----------------------> |
    | <--- result ----------------------- |
    | ---- shutdown ---------------------> |
    | <--- bye -------------------------- |
```

- 工作进程在材质集准备就绪后输出且仅输出一行 `hello`。监督进程不得在收到 `hello` 前发送任务。
- 同一时间只处理一个任务。工作进程逐行顺序处理；队列和并发策略由监督进程管理。
- 关闭 stdin 等同于 `shutdown`。工作进程完成当前任务、输出 `bye`，然后以退出码 0 退出。
- 监督进程关闭期间，排队中和正在计算哈希的请求收到 `SHUTDOWN`；活动任务可在 10 秒宽限期内完成。每个已接受请求都会在 `bye` 前收到一个终态结果，包括工作进程在其 stdout 读取器交付结果之前退出的情况。

### 消息

```json
{"type":"hello","protocolVersion":5,"engineVersion":"0.5.0","platform":"windows","cores":12,
 "cpuQuota":null,"memoryLimitBytes":51401564160,"memoryAvailableBytes":21526179840,
 "suggestedWorkers":4,"suggestedThreads":3,"suggestedMaxQuads":54313181,
 "cacheBytes":10763089920,
 "backends":["cpu","auto"],
 "defaultTier":{"width":2048,"height":2048,"supersample":2},
 "video":{"available":true,"formats":["mp4","gif"],
          "encoders":["auto","software","nvenc","qsv","amf"],
          "ffmpegVersion":"7.0","maxFrames":1800,"maxDurationSeconds":60,
          "hardwareProbe":"lazy"}}
{"type":"render","id":"...","input":{...},...}
{"type":"result","id":"...","ok":true,...}
{"type":"result","id":"...","ok":false,...}
{"type":"shutdown"}
{"type":"bye"}
```

`hello` 只在材质集准备就绪后输出，因此监督进程可以根据 `suggestedWorkers` 和 `suggestedThreads` 配置进程池，而不必猜测主机容量。这些值来自 Linux 上的 cgroup 限制和 Windows 上的 `GlobalMemoryStatusEx`；命令行中的相同数据见 `blockscope capacity --json`。`cacheBytes` 是有效的场景/网格缓存预算；`supervise` 根据每个工作进程的内存上限推导它，并传给每个子进程，而独立工作进程收到 `0` 时会根据可用内存推导该值。

v5 中即使 ffmpeg 不可用，也会包含 `video`。ffmpeg 缺失或版本低于 4.4 时，`available` 为 false；此时对象带有 `reason`，且 `formats`/`encoders` 为空。`encoders` 列出本地 ffmpeg 编译支持的 H.264 编码器，以及 `auto` 和 `software`；列出的硬件编码器仍可能无法通过设备探测，最终以结果中返回的 `encoder` 为准。硬件探测采用延迟执行，其结果在进程生命周期内缓存。

## 内容、报告与缓存标识

协议 5 默认包含普通实体、附件和依赖 NBT 的方块实体细节。可选布尔字段 `includeEntities` 与 `includeBlockEntityDetails` 相互独立；省略时继承进程默认值（均为 true，除非启动 `serve`/`supervise` 时使用 `--no-entities` 或 `--no-block-entity-details`）。关闭实体不会关闭告示牌文字；关闭细节仍保留基础方块模型。`--ignore-block-entity-nbt` 单独控制解析。

成功的图片和视频结果包含 `renderReport`：`schemaVersion: 1`、`content`（实际开关）、`renderBounds`（`min`、`maxExclusive`）、`entities`（补充网格统计）、`resources`（分类的方块/实体/物品/文字资源诊断和缺失纹理路径）、有序 `diagnostics` 和实际后端 `backendUsed`（包括 CPU 回退）。它与保持不变的解析 manifest schema 1、scene hash 独立。CLI JSON 使用相同报告；mesh/materials 不执行光栅化，后端标记为 `"none"`。

缓存区分输入哈希和实际内容开关。网格选项、资产配置、模型/catalog 代码及报告版本在每个工作进程中固定，因此属于进程级缓存标识，不在每次请求中重新计算哈希。进程存活期间资产内容必须保持不变；修改资源包、jar、模型或二进制后须重启。调用方提供哈希时，匹配的内容变体仍可在不读取文件路径的情况下命中；不同开关不能复用另一变体。

流式补充内容明确返回 `STREAM_MESH_UNSUPPORTED`；可显式关闭不需要的内容层，以流式渲染剩余方块。基础模型越界仍保留扩展渲染 bounds，无须完整 mesh。CLI DDA 可使用补充分页，但需要按位置替换基础方块的场景返回 `DDA_REPLACEMENT_UNSUPPORTED`，应使用 `--backend cpu`，不会静默丢层或重复主体。客户端提交任务前必须接受协议 5；旧协议客户端必须拒绝握手。

## 渲染请求

| 字段 | 类型 | 默认值 | 说明 |
| --- | --- | --- | --- |
| `type` | string | 必填 | `"render"` |
| `id` | string | 必填 | 1-64 个 `[A-Za-z0-9_-]` 字符，结果中原样返回 |
| `input.path` | string | 必填 | `.litematic` 的绝对路径 |
| `input.hash` | string | 可选 | 调用方声明的 SHA-256 标识；缓存命中时工作进程信任该值且不读取路径，未命中时验证文件，不匹配则失败 |
| `views` | number[] | `[45]` | 互不重复的偏航角，单位为度，必须有限，范围 `0..=360`；最多 64 项 |
| `width` | integer | `1024` | `1..=4096` |
| `height` | integer | `1024` | `1..=4096` |
| `supersample` | integer | `2` | `1..=4`；内部像素数必须在限制内 |
| `lighting` | string | `simple-ao-v1` | `flat-v1` 或 `simple-ao-v1` |
| `background` | string | `transparent` | `transparent`、`#RRGGBB` 或 `#RRGGBBAA` |
| `textureFilter` | string | `nearest` | `nearest` 或 `linear` |
| `format` | string | `png` | `png`、`mp4` 或 `gif` |
| `animation` | object | 不提供 | `mp4`/`gif` 必填；`png` 拒绝此字段 |
| `encoder` | string | `auto` | `auto`、`software`、`nvenc`、`qsv`、`amf`、`videotoolbox` 或 `vaapi`；仅限视频 |
| `quality` | string | `medium` | `low`、`medium` 或 `high`；仅限视频 |
| `outputDir` | string | 必填 | 绝对目录；不存在时创建 |
| `threads` | integer | `0` | 网格和光栅器线程数；`0` 使用全部核心，上限为 256 |
| `backend` | string | `auto` | `cpu`、`gpu` 或 `auto`；`cpu` 保证字节级一致，`gpu` 在没有可用硬件适配器时失败 |
| `streamMesh` | string | `off` | `off`、`on` 或 `auto`；不保留完整网格的分页流式处理，仅支持单视图 |
| `elevation` | number | `30` | 单位为度，范围 `-89.9..=89.9` |

`width * height` 不得超过 16,777,216 个输出像素。超采样会同时放大两条边，因此内部图像不得超过 33,554,432 个像素。工作进程在解析输入或构建网格之前，会验证所有渲染选项并创建 `outputDir`。

### 动画请求

`animation` 与 CLI 时间线具有相同结构：

| 字段 | 类型 | 默认值 | 说明 |
| --- | --- | --- | --- |
| `keyframes` | object[] | 必填 | 1..=64 个 `{time, yaw, elevation}` 条目；时间严格递增 |
| `duration` | number | 最后一个关键帧的时间 | `0 < duration <= 60`；必须覆盖最后一个关键帧 |
| `fps` | integer | MP4 为 30 / GIF 为 15 | `1..=60` |
| `loop` | boolean | `true` | 循环片段不包含重复的终点 |
| `easing` | string | `linear` | `linear` 或 `smooth` |

视频任务始终使用完整网格，因此必须省略 `streamMesh` 或将其设为 `off`。`views` 与 `animation` 互斥，`elevation` 来自关键帧，而不是渲染选项。MP4 使用 H.264 `yuv420p`，因此要求不透明背景和偶数尺寸；GIF 接受 `transparent`。视频默认背景是不透明黑色，不同于 PNG 的透明默认值。`png` 会拒绝 `encoder` 和 `quality`。

`auto` 首次使用时按请求的输出尺寸探测硬件编码器，然后回退到 `libx264`。显式指定的硬件编码器必须已编译进 ffmpeg，且在该尺寸下可用；否则返回 `ENCODER_UNAVAILABLE`，不会静默回退。

`backend` 默认为 `auto`。工作进程采用确定性策略：只有存在硬件适配器、场景跨度在 f32 安全范围内、分配量在显存 60% 的工作集内、至少有 10,000 个四边形，且预测有 5% 的性能收益时，才选择 GPU。因此 `auto` 可能返回近似的 GPU 输出；要求精确结果的调用方必须发送 `cpu`。显式 `gpu` 请求会返回 `BACKEND_UNAVAILABLE`，而不是静默使用 CPU。投影末地传送门及末地网关材质在启用 `gpu` 功能的构建中按普通规则处理：遵循正常的适配器与预算准入，以静态第零相位投影，`backendUsed` 报告实际渲染的后端。未启用 `gpu` 功能的构建中，实际提交此类材质的请求会回退到 CPU，并报告 `backendUsed: "cpu"`。网关光柱效果不包括在内。`streamMesh=on` 支持一个视图；多视图请求必须省略它或使用 `off`。流式处理绕过场景/网格缓存。

路径必须是绝对路径。工作进程以 `INVALID_REQUEST` 拒绝相对路径，因此行为不依赖工作进程的工作目录。

协议有意不提供 `timeoutMs`：监督进程通过终止并重启工作进程实施超时。引擎无法在图块处理过程中可靠地中断自身的光栅器。

### 示例：单视图

```json
{
  "type": "render",
  "id": "a1",
  "input": { "path": "/data/model.litematic" },
  "views": [45],
  "width": 1024,
  "height": 1024,
  "supersample": 2,
  "lighting": "simple-ao-v1",
  "background": "transparent",
  "format": "png",
  "outputDir": "/tmp/jobs/a1"
}
```

### 示例：多视图

```json
{
  "type": "render",
  "id": "a2",
  "input": { "path": "/data/model.litematic", "hash": "578cffa3..." },
  "views": [45, 225],
  "width": 2048,
  "height": 2048,
  "supersample": 2,
  "background": "#202830",
  "textureFilter": "nearest",
  "outputDir": "/tmp/jobs/a2"
}
```

### 示例：视频

```json
{
  "type": "render",
  "id": "v1",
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
    "fps": 30
  },
  "encoder": "auto",
  "quality": "medium",
  "outputDir": "/tmp/jobs/v1"
}
```

## 渲染结果

```json
{
  "type": "result",
  "id": "0f8f...",
  "ok": true,
  "inputHash": "578cffa3...",
  "sceneHash": "fc8e1419...",
  "cacheHit": false,
  "outputs": [
    {
      "kind": "image",
      "path": "/tmp/jobs/0f8f/a-45.png",
      "yaw": 45,
      "width": 1024,
      "height": 1024,
      "bytes": 1484,
      "renderMs": 204.1,
      "pngMs": 5.2
    }
  ],
  "timings": {
    "parseMs": 24.1,
    "meshMs": 148.2,
    "renderMs": 409.0,
    "pngMs": 10.4,
    "totalMs": 592.5
  },
  "statistics": {
    "triangles": 359110,
    "culledBackfaces": 146996,
    "textures": 206,
    "backendUsed": "cpu"
  }
}
```

- `outputs` 保持 `views` 的顺序，每个视图对应一个条目。
- 单视图输出文件为 `{id}.png`，多视图为 `{id}-{yaw}.png`。调用方必须为每个任务使用唯一的 `id`（及 `outputDir`）；重复 id 会覆盖相同路径。请求中重复的偏航角会被以 `INVALID_RENDER_OPTIONS` 拒绝，包括解析为同一 `f32` 角度的不同 JSON 数字。
- 工作进程为相同 `inputHash` 复用已解析场景和网格时，`cacheHit` 为 `true`；此时 `parseMs` 和 `meshMs` 均为 `0`。请求包含 `input.hash` 时，会在读取文件之前判断缓存命中。调用方省略该字段时，监督进程会用为路由计算的哈希填充 `input.hash`。
- `sceneHash` 描述实际渲染的场景。
- `timings` 是整个任务按墙钟时间汇总的耗时。
- `statistics` 仅供参考；使用方不得依赖 `triangles` 以外的字段。

### 视频结果

视频任务返回一个输出条目：

```json
{
  "type": "result",
  "id": "v1",
  "ok": true,
  "inputHash": "578cffa3...",
  "sceneHash": "fc8e1419...",
  "cacheHit": false,
  "outputs": [
    {
      "kind": "video",
      "path": "/tmp/jobs/v1/v1.mp4",
      "format": "mp4",
      "width": 1024,
      "height": 1024,
      "frames": 180,
      "fps": 30,
      "durationSeconds": 6,
      "looped": true,
      "easing": "linear",
      "bytes": 148400,
      "encoder": "h264_nvenc",
      "renderMs": 2400.1,
      "encodeMs": 180.4
    }
  ],
  "timings": {
    "parseMs": 24.1,
    "meshMs": 148.2,
    "renderMs": 2400.1,
    "encodeMs": 180.4,
    "totalMs": 2760.4
  },
  "statistics": {
    "triangles": 359110,
    "culledBackfaces": 146996,
    "textures": 206,
    "backendUsed": "gpu"
  }
}
```

- 输出文件位于 `outputDir` 中，名称为 `{id}.mp4` 或 `{id}.gif`。
- `encoder` 是实际运行的 ffmpeg 编码器名称，包括 `auto` 选择硬件的情况。
- `statistics` 描述第一个渲染帧。
- 固定 ffmpeg 构建和编码器时，视频输出在视觉上具有确定性，但不保证字节级一致，也不纳入 PNG 黄金测试套件。

## 错误

```json
{
  "type": "result",
  "id": "0f8f...",
  "ok": false,
  "error": { "code": "OUTPUT_TOO_LARGE", "message": "...", "retryable": false }
}
```

| 错误码 | 可重试 | 原因 |
| --- | --- | --- |
| `INVALID_REQUEST` | 否 | JSON 格式错误、缺少字段、相对路径、输入不是普通文件 |
| `INVALID_RENDER_OPTIONS` | 否 | 尺寸、仰角、光照、背景或线程数无效 |
| `OUTPUT_TOO_LARGE` | 否 | 超过输出像素限制、超采样限制或单边 4096 限制 |
| `INPUT_TOO_LARGE` | 否 | 原始输入超过解析器输入上限 |
| `INVALID_NBT` | 否 | NBT 解码失败 |
| `RESOURCE_LIMIT` | 否 | 达到解析器或场景资源限制 |
| `INVALID_LITEMATIC` | 否 | 文件损坏或不受支持 |
| `ASSET_SOURCE_REQUIRED` | 否 | `materials` 需要资源包或客户端 jar |
| `ASSET_READ_FAILED` | 否 | 无法读取资源包或 jar 中的资源 |
| `ASSET_LIMIT` | 否 | 资源超过大小限制 |
| `ASSET_SOURCE_UNSUPPORTED` | 否 | 不支持该资源包或 jar 格式 |
| `INPUT_HASH_MISMATCH` | 否 | `input.hash` 与文件不匹配 |
| `MESH_LIMIT_EXCEEDED` | 否 | 超过网格限制 |
| `PAGE_LIMIT_EXCEEDED` | 否 | 超过网格页限制 |
| `BUSY` | 是 | 监督进程队列已满 |
| `SHUTDOWN` | 是 | 监督进程正在排空任务，已停止接受新任务 |
| `MEMORY_LIMIT` | 是 | 工作进程超过其内存上限 |
| `PNG_ENCODE_FAILED` | 可能 | 编码器失败；重试一次 |
| `TEMP_STORAGE_FAILED` | 是 | 半透明溢写无法创建、写入或读取临时桶文件 |
| `TRANSLUCENT_BUDGET_EXCEEDED` | 否 | 在没有溢写存储的目标上，半透明几何体超过内存预算 |
| `BACKEND_UNAVAILABLE` | 否 | 显式 `gpu` 没有可用硬件适配器、安全精度或显存预算 |
| `GPU_RENDER_FAILED` | 否 | GPU 设备丢失，或提交绘制后发生失败 |
| `ANIMATION_INVALID` | 否 | 关键帧、时长、fps、缓动、格式组合或视频尺寸/背景无效 |
| `FFMPEG_NOT_FOUND` | 否 | ffmpeg 缺失，或 `--ffmpeg` 未指向可执行文件 |
| `FFMPEG_VERSION_UNSUPPORTED` | 否 | ffmpeg 低于 4.4，或无法解析其版本 |
| `ENCODER_UNAVAILABLE` | 否 | 请求的硬件编码器未编译，或在该输出尺寸下不可用 |
| `VIDEO_TOO_LARGE` | 否 | GIF 帧存储将超过 4 GiB 临时预算 |
| `VIDEO_TEMP_FAILED` | 是 | 视频临时存储或原子输出替换失败 |
| `FFMPEG_FAILED` | 是 | ffmpeg 以非零退出码退出，或其输入管道已关闭 |
| `IO_ERROR` | 可能 | 输入或输出文件访问失败 |
| `INTERNAL_ERROR` | 可能 | 程序缺陷；重试一次，然后报告 |
| `TIMEOUT` | 是 | 由监督进程发出，而非引擎 |

解析器错误还会透传其稳定的 `LitematicErrorCode` 名称，例如 `INVALID_PALETTE`、`INVALID_REGION_BOUNDS` 和 `BLOCK_STATE_DATA_LENGTH_MISMATCH`。

`retryable` 仅供参考。重试任务必须是幂等的：输出写入新目录或原地覆盖，且任务结束后不保留状态。

## 监督进程

`blockscope supervise` 在自身 stdio 上使用相同协议，并管理由 `blockscope serve` 子进程组成的进程池：

```json
{
  "type": "hello",
  "protocolVersion": 5,
  "engineVersion": "0.5.0",
  "platform": "linux",
  "cores": 4,
  "memoryLimitBytes": 8589934592,
  "workers": 2,
  "threadsPerWorker": 2,
  "queueLimit": 4,
  "cacheEntries": 1,
  "timeoutSeconds": 60,
  "videoTimeoutSeconds": 600,
  "memoryLimitPerWorkerBytes": 3650722201,
  "suggestedMaxQuads": 17000000,
  "defaultTier": { "width": 2048, "height": 2048, "supersample": 2 },
  "video": {
    "available": true,
    "formats": ["mp4", "gif"],
    "encoders": ["auto", "software", "nvenc"],
    "ffmpegVersion": "7.0",
    "maxFrames": 1800,
    "maxDurationSeconds": 60,
    "hardwareProbe": "lazy"
  }
}
```

- 进程池大小和线程数默认取自 `blockscope capacity`；`--workers`、`--threads`、`--queue` 和 `--cache` 可以覆盖这些值。
- 任务先排队，再分发给空闲工作进程。队列有界；队列满时返回 `BUSY`。
- 重复输入会路由到已缓存它的工作进程，因此第二次渲染相同文件会跳过解析和网格构建。
- 工作进程在任务中途退出时，产生 `INTERNAL_ERROR` 并重启。
- 超过 `--timeout`（默认 60 秒，`0` 禁用）的任务会被终止，并在新工作进程上重试一次，之后返回 `TIMEOUT`。`format` 为 `mp4` 或 `gif` 的请求改用 `--video-timeout`（默认 600 秒）。
- 监督进程只解析一次 `--ffmpeg PATH`，在 `hello.video` 中报告，并将其传给每个工作进程。请求不能覆盖可执行文件路径。
- 工作进程超过内存上限（可用内存的 85% 除以进程池大小，或通过 `--memory` 以 MiB 指定）时，会以相同方式被终止，并返回 `MEMORY_LIMIT`。
- 无法安全表示的内存和超时选项会在工作进程启动前被以 `INVALID_RENDER_OPTIONS` 拒绝。
- 工作进程并行运行，因此结果可能乱序到达；请按 `id` 匹配。
- 被终止的工作进程会在替换前被回收，因此进程池不会积累僵尸进程。监督进程死亡会关闭工作进程的管道，使工作进程在 stdin EOF 时退出。

## 跨平台规则

| 项目 | Linux | Windows | macOS |
| --- | --- | --- | --- |
| 协议 I/O | 管道字节 | 管道字节 | 管道字节 |
| 优雅停止 | stdin EOF 或 `shutdown` | stdin EOF 或 `shutdown` | stdin EOF 或 `shutdown` |
| 终止策略 | 10 秒宽限后 `SIGKILL` | 10 秒宽限后 `TerminateProcess` | 10 秒宽限后 `SIGKILL` |
| 子进程清理 | 由监督进程回收；管道关闭时退出 | 由监督进程回收；管道关闭时退出 | 由监督进程回收；管道关闭时退出 |
| RSS 来源 | `/proc/<pid>/status` `VmRSS` | `K32GetProcessMemoryInfo` 工作集 | `proc_pidinfo` `pti_resident_size` |
| 临时目录 | `$TMPDIR` | `%TEMP%` | `$TMPDIR` |
| 路径分隔符 | `/` | `/` 或 `\`；要求绝对驱动器路径 | `/` |
| 非 UTF-8 路径 | 拒绝 | 不可能；所有路径都是 UTF-16，以 UTF-8 发送 | 拒绝 |
| 原子文件替换 | 重命名 | 先删除再重命名，或 `ReplaceFile` | 重命名 |

支持中文和其他非 ASCII 文件名，因为所有路径都以 UTF-8 通过管道传输。Windows 上的监督进程必须以 UTF-8 读取管道，不能使用控制台代码页。

引擎绝不能依赖控制台：不输出颜色码，不显示交互提示，不从 TTY 读取。

## 监督进程契约

- 启动 `N` 个工作进程，每个使用 `T` 个光栅器线程，使 `N * T <= physical cores`。参考：12 线程机器使用 `2 x 6`。
- 按 `inputHash` 路由任务，使重复输入落到已持有其快照和网格缓存的工作进程。冷工作进程只需承担一次材质加载开销。
- 队列深度有界。队列满时返回繁忙响应，而不是不断增加内存。
- 每个任务设置超时，超时后终止并重启工作进程，重试一次，然后返回 `TIMEOUT`。
- 工作进程崩溃时重启；正在执行的任务重试一次。
- 任务正在执行时，绝不向该工作进程的 stdin 写入协议数据。

## 版本管理

- `protocolVersion` 是整数，在发生破坏性变更时递增。
- 新增可选请求字段和新增响应字段不属于破坏性变更。
- 删除字段、重命名字段或更改默认值属于破坏性变更。
- 请求不携带 `protocolVersion`；客户端在发送任务前比较 `hello` 中的值。未知请求 `type` 返回 `INVALID_REQUEST`，工作进程继续运行。

## 非目标

- 取消正在运行的任务。
- 流式或渐进式输出。
- 音频、字幕、叠加层或场景动画。
- 进程内任务队列或多任务批处理。

## 覆盖限制

`serve` 和 `supervise` 接受 `--force-limits`，它会提高该进程的解析器、网格和渲染上限。该选项在 stderr 输出警告，适用于离线处理超大原理图，而不是默认服务配置。

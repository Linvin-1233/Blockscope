---
title: "引擎协议（v6）"
description: "通过标准输入输出调用 serve 或 supervise：握手、渲染请求、文件结果、缓存、重试与关闭。"
---

本文描述**协议 v6**。v0.6.0 和 v0.6.1 发布包使用 v5，v0.5.2 使用 v4。提交任务前检查 `hello.protocolVersion`；`engineVersion` 不表示协议版本。v6 将 PNG 的默认模式从 `off` 改为 `auto`，视频不变。仅支持 v5 的客户端在升级前必须拒绝 v6 握手。若需保留 v5 默认的 PNG 行为，请显式发送 `"streamMesh": "off"`。

每条 `render` 请求对应一条 `result`，包含同一 `.litematic` 文件的多视角请求。引擎将输出文件写入磁盘，管道仅传输 JSON 消息，不传输文件内容。`blockscope serve` 顺序执行任务，`blockscope supervise` 提供队列、并行工作进程和超时控制。启动示例见[常驻服务](/zh/user/service)。

## 连接与 `hello` 握手

子进程的 stdin、stdout 和 stderr 应使用独立管道。管道按无 BOM 的 UTF-8 直接读写，不经过 Windows 控制台代码页。每条消息为**一行 JSON 对象**，以 `\n` 结尾并刷新；读取端也接受 `\r\n`。客户端须持续读取 stdout 协议消息，并独立收集 stderr 诊断。

- 每行**请求**最多 1 MiB（1,048,576 字节，含行尾）。请求须为 `supervise` 转发时可能补入的哈希预留空间。此上限不适用于结果。
- 空白行不产生响应。读取端将超长行读至行尾并丢弃；超长行、无效 UTF-8、错误 JSON 或未知 `type` 返回 `INVALID_REQUEST`，不终止会话。
- `serve` 初始化材质和视频能力后发送一次 `hello`。`supervise` 依次启动 `serve` 子进程，逐个等待并校验 `hello`，每个最多 30 秒，全部就绪后发送自己的 `hello`。监督进程以 `PROTOCOL_MISMATCH` 拒绝 v5 工作进程的握手。握手前退出不会产生任务结果；诊断依据为退出状态和 stderr，例如资源包打开失败或 `PROTOCOL_MISMATCH`。

以下只摘录客户端必须检查的两个字段：

```json
{"type":"hello","protocolVersion":6}
```

请求不带版本号。只实现 v6 的客户端遇到其他版本应停止发送。新增可选请求字段或响应字段不要求升级协议，读取端应容忍额外字段；删除、重命名字段或改变默认语义需要升级协议。

| `hello` 字段 | 语义 |
| --- | --- |
| `engineVersion`、`platform`、`cores`、`memoryLimitBytes`、`memoryAvailableBytes` | 进程启动时的版本、平台和容量。`cores` 是可用并行度，不是物理核心数。 |
| `backends`、`video` | `cpu`、`auto` 始终列出，编译了 GPU 支持才列出 `gpu`。列出不代表设备可用。视频能力见下文。 |
| `defaultTier`、`defaultLod`、`suggestedMaxQuads`、`cacheBytes` | `defaultTier` 是建议的 `width`、`height`、`supersample`，不会自动填入请求。`defaultLod` 为 1；四边形数是建议预算，不是保证可处理的数量。`cacheBytes` 按工作进程计。 |
| 仅 `serve`：`suggestedWorkers`、`suggestedThreads`、`cpuQuota` | 进程池配置建议。`cpuQuota` 以核为单位，未知或不限为 `null`；`blockscope capacity --json` 的 `cpuQuotaMilli` 以千分之一核为单位。 |
| 仅 `supervise`：`workers`、`threadsPerWorker`、`queueLimit`、`cacheEntries`、`memoryLimitPerWorkerBytes`、`timeoutSeconds`、`videoTimeoutSeconds` | 实际进程池配置。超时或单进程内存上限未启用时，相应字段为 `null`。 |

## `render` 请求

示例路径须对应引擎主机上可读的文件和可写的目录。Windows 路径可使用 `C:/data/model.litematic`，或在 JSON 中以 `\\` 转义反斜杠。

```json
{"type":"render","id":"pair","input":{"path":"/data/model.litematic"},"views":[45,225],"width":512,"height":512,"supersample":1,"backend":"cpu","outputDir":"/jobs/pair"}
```

### 路径和权限

`type` 必须为 `render`。`id`、`input.path`、`outputDir` 是必填字符串。`id` 限 1–64 个 ASCII 字符，取自 `[A-Za-z0-9_-]`。每个任务应使用独立 ID 和输出目录；引擎不去重，可能覆盖已有文件。

`input.path` 和 `outputDir` 必须是绝对路径。读取时要求输入为普通文件，默认最多 64 MiB。工作进程可能在后续校验失败前创建输出目录。可选的 `input.hash` 为原始文件字节的完整 SHA-256，以 64 位十六进制字符串表示，不区分大小写；未知时应省略，不接受空字符串。

**绝对路径检查不是沙箱。** 进程以自己的权限读写文件。对外接收上传时，由可信服务分配路径、控制目录和链接、校验参数并决定是否传哈希。不要把外部请求原样转发：监督进程可能在工作进程校验参数之前读取输入，缓存命中还可能跳过读文件。不同信任域应隔离进程和缓存。错误消息可能包含本机路径。

### 图片和通用选项

| 字段 | 默认值 | 取值和作用 |
| --- | --- | --- |
| `format` | `png` | `png`、`mp4`、`gif`，不区分 ASCII 大小写。 |
| `views` | `[45]` | PNG 省略或传 `[]` 都用默认值。最多 64 个有限偏航角，范围 0°–360°，按 `f32` 转换后的值判重。 |
| `elevation` | `30` | PNG 共用的仰角，范围 −89.9°–89.9°。 |
| `width`、`height` | 各 `1024` | 整数，单位为像素。每边固定留白 16 像素，宽高都必须大于 32 且不超过 4096。 |
| `supersample` | `2` | 整数 1–4，宽高同时放大。 |
| `lighting`、`textureFilter` | `simple-ao-v1`、`nearest` | 光照也可用 `flat-v1`，纹理过滤也可用 `linear`。 |
| `background` | PNG 为 `transparent`，视频为 `#000000` | `transparent`、`#RRGGBB` 或 `#RRGGBBAA`。MP4 不保留透明度。 |
| `threads` | 继承工作进程 | 整数 0–256。显式传 `0` 按可用并行度自动选择，并非继承进程池的线程数。 |
| `backend` | `auto` | `cpu`、`gpu`、`auto`。逐字节比较 PNG 时选 `cpu`。 |
| `streamMesh` | `auto` | PNG 的 `auto` 与 `on` 对每个视角使用流式网格，`off` 构建可缓存的完整网格。视频需省略此字段或设为 `off`。 |
| `includeEntities`、`includeBlockEntityDetails` | 分别继承进程设置 | 布尔值，默认都为 `true`。`--no-entities` 和 `--no-block-entity-details` 分别改变默认值，请求可以覆盖。 |

按每个视角或每帧计算，默认要求 `width × height ≤ 16,777,216`，且 `width × height × supersample² ≤ 33,554,432`。例如 4096 × 4096 在 1 倍采样下符合限制，2 倍会返回 `OUTPUT_TOO_LARGE`。

两个内容开关相互独立。关闭普通实体和附属物不会关闭告示牌文字；关闭方块实体细节仍会绘制基础模型。启动时若指定 `--ignore-block-entity-nbt`，请求不能恢复已跳过的 NBT，要求显示细节时报告会记录 `BLOCK_ENTITY_NBT_IGNORED`。

流式网格只改变内部处理方式，每个视角仍生成一张完整 PNG。流式路径包含补充几何，也将外伸模型计入取景范围。引擎在绘制前选择后端，不会用完整网格重试。

PNG 的 `auto` 综合考虑设备、坐标精度、显存预算、网格规模、采样像素、线程数和视角数。选择策略见[渲染](/zh/rendering)，不是协议保证。面向相机的模型、需要特殊纹理处理的实体，以及未编译 GPU 支持时的传送门投影效果，都可能让显式 `gpu` 请求先改用 CPU。其他情况下，无法使用指定的 GPU 通常会返回 `BACKEND_UNAVAILABLE`。

### 视频能力与请求字段

视频请求应以 `hello.video` 为能力依据。进程启动时探测 `--ffmpeg PATH` 或 `PATH` 中的 `ffmpeg`，`supervise` 将配置路径传给各工作进程，请求不能替换可执行文件。ffmpeg 缺失、版本无法识别或低于 4.4 等情况使 `available` 为 `false`，由 `reason` 说明原因；`formats` 和 `encoders` 为空，`ffmpegVersion` 为 `null`。PNG 不受影响。

以下请求在 2 秒内将相机偏航从 45° 插值至 405°，共采样 20 帧。最后一帧位于 1.9 秒，循环不重复起始姿态。

```json
{"type":"render","id":"orbit","input":{"path":"/data/model.litematic"},"format":"mp4","width":512,"height":512,"supersample":1,"animation":{"keyframes":[{"time":0,"yaw":45,"elevation":30},{"time":2,"yaw":405,"elevation":30}],"fps":10},"outputDir":"/jobs/orbit"}
```

MP4 和 GIF 必须提供 `animation`，省略 `views` 和顶层 `elevation`，`streamMesh` 只能省略或为 `off`。PNG 不接受 `animation`、`encoder` 或 `quality`。

| 字段 | 约束 |
| --- | --- |
| `animation.keyframes` | 1–64 个 `{time,yaw,elevation}` 对象。时间以秒计，非负且严格递增。偏航角必须有限，按原值插值，不归一到一圈；仰角与 PNG 同范围。关键帧范围外保持首帧或末帧姿态。 |
| `animation.duration` | 默认取最后一个关键帧的时间，必须大于 0 且覆盖最后一个关键帧。只有一个 0 秒关键帧时须显式指定时长。 |
| `animation.fps`、`animation.loop` | 帧率为整数 1–60，MP4 默认 30，GIF 默认 15。`loop` 默认 `true`。 |
| `animation.easing` | 默认 `linear`。`smooth` 在每段内把归一化进度 `t` 映射为 `t²(3−2t)`。 |
| 顶层 `encoder`、`quality` | 编码器默认 `auto`；质量为 `low`、`medium`（默认）或 `high`。编码器与渲染 `backend` 相互独立。 |

帧号从 0 开始，第 `i` 帧在 `i / fps` 秒采样。循环时帧数为 `floor(duration × fps)`，至少 2 帧；非循环时再加 1 帧。默认上限为 60 秒和 1800 帧，见 `video.maxDurationSeconds` 和 `video.maxFrames`。因此 60 秒、30 fps 的非循环请求有 1801 帧，会被拒绝。

- **MP4**：宽高必须为偶数；使用不透明背景，`transparent` 会被拒绝。`video.encoders` 列出 `auto`、`software` 及 ffmpeg 编译支持的硬件选项：`nvenc`、`qsv`、`amf`、`videotoolbox`、`vaapi`。`hardwareProbe` 为 `lazy`：`auto` 按输出尺寸探测硬件，按进程和尺寸缓存结果，没有可用设备则选 `libx264`。指定硬件不可用时返回 `ENCODER_UNAVAILABLE`，不自动换编码器。`loop` 控制采样，不保证播放器循环播放 MP4。
- **GIF**：支持 `transparent`，只接受 `auto` 或 `software`，实际编码器为 `gif`。输出目录中的临时 RGBA 帧文件需要 `width × height × 4 × 帧数` 字节，上限 4 GiB；还需为调色板和成品预留空间。

只支持相机动画，不支持场景动画、音频、字幕或叠加层。

## 请求接收、缓存与资源限制

`serve` 逐行顺序处理，一次执行一个任务。`supervise` 使用相同请求格式，每个工作进程一次执行一个任务，结果可能乱序。协议不提供独立的接收确认、批量请求或单任务取消消息。

1. **接收。** `--workers` 和 `--threads` 默认为 `0`，由容量建议决定，显式设置各自最多 256。两者乘积超过 `cores` 时会告警。`--queue 0` 表示 `queueLimit = 2 × workers`。若正在算哈希、排队和执行的任务总数已达到 `workers + queueLimit`，新请求直接收到 `BUSY`，不读取文件。
2. **路由。** 若未提供 `input.hash`，监督进程在单独的线程中按 64 MiB 上限读文件并求哈希，成功则补入请求；失败则交给工作进程处理。分发时优先让空闲进程处理它上次接过的同哈希输入，不保证命中或严格先来先服务。
3. **查缓存。** 解析场景和可选的完整网格按输入哈希和两个实际内容开关区分。工作进程信任给定哈希，命中时不打开输入文件，路径已失效也可能成功。未命中则读取并核对哈希，不符返回 `INPUT_HASH_MISMATCH`。直接调用 `serve` 且不传哈希时，先读文件再查缓存。流式 PNG 可复用已解析的场景，但不读取完整网格缓存，每个视角均重新构建几何。任务期间不要改输入；更换资源包、jar、模型或程序后重启进程池。
4. **执行。** 从分发开始，每次尝试单独计时，不含路由和排队。`--timeout` 默认 60 秒，MP4/GIF 改用 `--video-timeout`，默认 600 秒；各自设 `0` 可禁用对应的监督超时。没有请求级 `timeoutMs`。需要端到端时限时，客户端应另计排队、重启和重试时间。

`--memory` 以 MiB 指定单个工作进程的内存上限。默认 `0` 时，先将可用字节数按进程数整除，再取 `max(256 MiB, floor(每份 × 0.85))`；可用量为 0 时不设自动上限。监督进程约每 500 毫秒采样忙碌进程的常驻内存：Linux 读 `VmRSS`，Windows 读工作集，macOS 读 `pti_resident_size`。取不到样本就无法据此判定超限。这不是硬隔离，也不涵盖独立的 ffmpeg 进程或显存。

`--cache` 默认每进程保留 1 项，`0` 关闭。`--cache-bytes 0` 在进程池中通常取单进程内存上限的一半；未设上限时交给 `serve`，后者默认取可用内存的一半，未知时不限字节数。该预算用于估算和淘汰旧项，开启缓存时即使最新一项单独超出预算也会保留。

两个命令都接受 `--force-limits`，会在 stderr 告警。它放宽部分解析、场景、网格、像素和视频时长/帧数限制，不改变请求行长度、4096 单边上限、采样倍数或 GIF 临时文件上限。仅用于可信的离线任务。

## `result` 响应

客户端按 `id` 匹配结果，由 `ok` 判断成功或失败。以下为 `pair` 成功结果的**字段节选**，省略哈希、耗时、统计和报告：

```json
{"type":"result","id":"pair","ok":true,"outputs":[{"kind":"image","path":"/jobs/pair/pair-45.png","yaw":45,"width":512,"height":512},{"kind":"image","path":"/jobs/pair/pair-225.png","yaw":225,"width":512,"height":512}]}
```

- `outputs` 中每项都有 `kind`、`path`、`width`、`height`、`bytes` 和 `renderMs`。按返回的路径取文件，不要自行拼接角度字符串。
- PNG 按 `views` 顺序返回，每项另有 `yaw`、`pngMs`。单视角文件名为 `{id}.png`，多视角为 `{id}-{yaw}.png`。
- 视频只有一项，`kind` 为 `video`，文件名为 `{id}.mp4` 或 `{id}.gif`。另有 `format`、`frames`、`fps`、`durationSeconds`、`looped`、`easing`、`encoder` 和 `encodeMs`。`encoder` 是实际使用的 ffmpeg 编码器名。不要用视频文件的字节一致性判断渲染是否正确。

| 成功结果字段 | 语义 |
| --- | --- |
| `inputHash`、`sceneHash`、`cacheHit` | 分别是原始文件哈希、解析后的场景哈希和是否复用了已解析场景。场景哈希不是成品哈希。命中时 `parseMs` 为 0，只有复用完整网格时 `meshMs` 才为 0。 |
| `timings` | `parseMs`、`meshMs`、`renderMs`、`pngMs` 或 `encodeMs`、`totalMs`，均为毫秒。`totalMs` 只涵盖本次工作进程处理，不含监督进程的等待和此前尝试。流式 PNG 视角按顺序渲染。完整网格的多个视角可并行，不能把各图耗时相加当作总耗时。流式 CPU 视角下，`meshMs` 是独占绘制区间之外的墙钟时间，包含建模以及与建模重叠的投机投影窗口；`renderMs` 是该独占绘制时间，并含渲染器设置与收尾。诊断细项 `project` 计入每次投影尝试，包括批次合并后被舍弃的投机工作，因此细项不能与 `meshMs`/`renderMs` 或彼此直接相加。 |
| `statistics` | `triangles`、`culledBackfaces`、`textures`、`backendUsed`。多视角取最后一个视角，视频取第一帧；不是全任务累计值。 |
| `renderReport` | 独立于解析清单的报告，`schemaVersion` 为 1。`content` 给出实际开关，`renderBounds` 用 `min` 和 `maxExclusive` 表示取景范围，`entities` 统计补充网格，`backendUsed` 给出实际渲染后端。 |
| `renderReport.resources`、`renderReport.diagnostics` | 前者含 `materials`、`entities`、`items`、`text` 和 `missingTexturePaths`；后者是有序诊断列表。即使 `ok` 为 `true`，也可能有资源缺失或内容被跳过。 |

## 失败与重试

`views: [45,45]` 在场景解析前触发选项校验错误：

```json
{"type":"result","id":"pair","ok":false,"error":{"code":"INVALID_RENDER_OPTIONS","message":"INVALID_RENDER_OPTIONS: duplicate view angle '45'","retryable":false}}
```

客户端应按 `error.code` 分支处理，将 `message` 用于诊断。请求结构无法解析时，即使原始 JSON 包含 ID，响应 `id` 也可能为空字符串；此类响应不能归属于最早提交的任务。

**监督重试机制独立于 `retryable` 字段。** 正常运行时，执行中工作进程退出、超时和内存超限共用一次监督重试机会。监督进程回收并替换工作进程，将任务放回队首；再次失败时，按最后原因返回 `INTERNAL_ERROR`、`TIMEOUT` 或 `MEMORY_LIMIT`。工作进程返回的错误结果原样转发，即使 `retryable` 为 `true` 也不自动重试。独立 `serve` 不提供监督重试。

| 错误码 | `retryable` | 客户端处理 |
| --- | --- | --- |
| `BUSY`、`SHUTDOWN` | `true` | 前者退避后重发，后者换到就绪的进程。 |
| `TIMEOUT`、`MEMORY_LIMIT` | `true` | 减少视角、尺寸或采样倍数，检查超时、并发和内存预算。 |
| `IO_ERROR`、`TEMP_STORAGE_FAILED`、`VIDEO_TEMP_FAILED` | `true` | 检查路径、权限、可用空间、半透明数据临时存储和视频文件替换。 |
| `PNG_ENCODE_FAILED`、`FFMPEG_FAILED`、`INTERNAL_ERROR` | `true` | 保留诊断，确认原因后有限次重试。持续失败时记录版本和脱敏请求。 |
| `INVALID_REQUEST`、`INVALID_RENDER_OPTIONS`、`ANIMATION_INVALID` | `false` | 分别检查消息结构、ID、路径及格式，渲染参数及互斥选项，时间线及视频尺寸或背景。 |
| `INPUT_HASH_MISMATCH`、`INPUT_TOO_LARGE`、`OUTPUT_TOO_LARGE`、`VIDEO_TOO_LARGE` | `false` | 核对原始字节和哈希，或缩小输入、内部像素数、GIF 帧文件。 |
| `INVALID_NBT`、`INVALID_LITEMATIC`、`UNSUPPORTED_LITEMATIC_VERSION`、`RESOURCE_LIMIT` 等 | `false` | 检查[文件结构与解析限制](/zh/litematic-format)。解析器还会返回 `INVALID_PALETTE`、`INVALID_REGION_BOUNDS`、`BLOCK_STATE_DATA_LENGTH_MISMATCH` 等具体错误码。 |
| `MESH_LIMIT_EXCEEDED`、`PAGE_LIMIT_EXCEEDED`、`COORDINATE_OVERFLOW`、`INVALID_MESH_OPTIONS` | `false` | 检查场景范围、网格预算和构建选项。 |
| `TRANSLUCENT_BUDGET_EXCEEDED` | `false` | 检查半透明几何量和目标平台的临时存储支持。 |
| `BACKEND_UNAVAILABLE`、`GPU_RENDER_FAILED` | `false` | 区分设备不可用和绘制失败。检查构建、驱动、精度与显存，或改用 `cpu`。 |
| `FFMPEG_NOT_FOUND`、`FFMPEG_VERSION_UNSUPPORTED`、`ENCODER_UNAVAILABLE` | `false` | 检查 ffmpeg 路径、版本、编码器和设备对该尺寸的支持。 |

`retryable` 只是建议，不表示操作没有副作用。PNG 在所有视角成功后才逐张发布；发布阶段失败时仍可能留下部分成品。视频先写临时文件，重命名失败时可能先删除已有目标再重试替换。只在成功后发布文件。连接中断且未收到结果时，任务状态未知，客户端重试应使用新的输出目录。

## 关闭与集成验证

需要保留全部任务结果的客户端，必须等待所有结果返回，再发送 `{"type":"shutdown"}` 或关闭 stdin，并持续读取至 `{"type":"bye"}`。提交任务后立即关闭 `supervise` 的 stdin 会触发关闭流程，而非排空队列。

- `serve` 顺序处理到关闭消息或 EOF，返回 `bye` 后正常退出。
- `supervise` 立即以 `SHUTDOWN` 结束排队和计算哈希中的请求。正在执行的任务有 10 秒宽限期；进程提前退出且未交付结果，或宽限期结束仍未完成时，也返回 `SHUTDOWN`。正常关闭时，每个已接受任务在 `bye` 前都有且只有一个最终结果。

集成验证应在新启动的 `serve` 中保留默认缓存，执行 `pair` 后以新 ID 和新输出目录重复请求。验证项包括输出顺序、第二次请求的 `cacheHit` 和归零的解析耗时；也可显式选 `off` 另测完整网格缓存，以及重复角度请求失败后的正常关闭。协议用例见 `crates/cli/tests/serve.rs`、`serve_video.rs`、`supervise.rs`，关闭时序见 `crates/cli/src/supervise/tests.rs`。

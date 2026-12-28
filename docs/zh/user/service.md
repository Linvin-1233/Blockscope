---
title: "服务模式"
description: "通过标准输入输出工作进程及进程管理器运行隔离的图片和视频任务。"
---

`serve` 在任务之间保留已加载资源，`supervise` 将请求分配给多个工作进程。两者均不监听网络端口。

启动子进程后，从标准输出读取 `hello` 并检查 `protocolVersion`。v0.6.1 发布包使用协议 v5，v0.5.2 使用 v4。下文的实体开关和 `renderReport` 需要 v5。升级引擎前，应先适配仅支持 v4 的客户端。

每个请求以单行 JSON 对象写入标准输入，并以换行符结束。示例为便于阅读采用多行格式，发送前需序列化为单行。

## 工作进程启动

```bash
blockscope serve --client-jar client.jar --threads 4 --cache 2
```

此命令加载 `client.jar`，每个任务默认使用 4 个线程，最多缓存 2 份已解析场景和网格。

- `--threads`：请求未指定 `threads` 时使用的默认线程数，上限为 256。
- `--cache`：缓存的已解析场景和网格数量上限。
- `--cache-bytes`：缓存估算字节预算。独立工作进程设为 `0` 时使用可用内存的一半。超出预算时先淘汰最早的条目，单个超大条目仍可保留。由 `supervise` 启动且未显式指定预算时，管理器根据每个进程的内存上限计算。
- `--greedy-mesh`：合并材质和光照相同的共面单位面，默认关闭。
- `--ffmpeg`：MP4/GIF 任务使用的外部 ffmpeg 程序，默认从 `PATH` 查找 `ffmpeg`。
- `--force-limits`：放宽资源上限，仅适用于可信输入。
- `--ignore-block-entity-nbt`：跳过方块实体 NBT，包括告示牌文字。

资源加载完成后，工作进程输出一行 `hello` 并开始接收任务。`hello.backends` 列出 `cpu`、`auto`；编译时启用 GPU 支持才会列出 `gpu`。列出 `gpu` 不代表当前环境存在可用硬件。

## 请求示例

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

该请求在 `/data/out` 下生成 `job-1-45.png` 和 `job-1-225.png`。单视角输出为 `job-1.png`。并发任务必须使用不同的 `id` 或输出目录，避免覆盖同一文件。

`input.path` 和 `outputDir` 必须为服务进程可访问的绝对路径，输入必须是普通文件。`views` 为空时默认为 `[45]`，最多接受 64 个不重复的角度。解析后的角度重复时，返回 `INVALID_RENDER_OPTIONS`。

### 后端选择

`backend` 默认为 `auto`，通常使用 CPU 处理小场景。选择 GPU 需要可用硬件适配器、符合 f32 精度保护和 60% 显存预算，并且成本模型预测耗时更低。`statistics.backendUsed` 报告实际后端。

逐字节比较图片时应指定 `cpu`。必须由 CPU 绘制的内容，例如始终朝向相机的模型，即使显式指定 `gpu` 也会选择 CPU。其他场景显式请求 `gpu` 而没有可用硬件时，返回 `BACKEND_UNAVAILABLE`。

在 `auto` 下，GPU 内存分配、驱动、精度或显存预算失败会在写入输出前回退到 CPU。首次 GPU 绘制之后的失败属于致命错误，不会产生部分 PNG。

### 缓存与网格流式渲染

- `streamMesh: "off"` 为默认值，构建可缓存的完整网格。具有完整网格时，多个视角可并行渲染。
- `streamMesh: "on"` 按网格页处理单个视角，不使用场景和网格缓存，不接受多视角。
- `streamMesh: "auto"` 对单视角 PNG 使用流式网格，对多视角使用完整网格。

`input.hash` 是调用方声明的可选 SHA-256 标识。命中缓存时，工作进程信任该值，不再读取文件；未命中时重新计算并校验摘要。`supervise` 转发为任务分配而计算的哈希，因此重复输入也可通过缓存跳过文件读取。

更改资源、模型、目录表或程序后，必须重启工作进程。工作进程不会在请求之间检查这些变化。

### 实体与文字

`includeEntities` 控制普通实体，`includeBlockEntityDetails` 控制告示牌文字等细节。两项默认为 `true`，可分别通过工作进程或管理器启动参数 `--no-entities` 和 `--no-block-entity-details` 更改默认值。不同组合使用独立缓存。

不兼容的流式请求返回 `STREAM_MESH_UNSUPPORTED`。保留补充几何时，应将 `streamMesh` 设为 `off`；也可关闭任务不需要的内容。伸出方块的基础模型仍兼容流式渲染，且计入取景范围。

成功结果包含 `renderReport`（schema 1），记录实际开关、取景范围、补充内容统计、诊断和 `backendUsed`。完整字段、结果与错误码见[引擎协议 v5](/zh/engine-protocol)。

## 视频任务

视频请求将 `format` 设为 `mp4` 或 `gif`，并提供 `animation`：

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

- 视频默认使用不透明黑色背景。MP4 还要求宽高为偶数；GIF 支持 `transparent`。
- 视频任务从关键帧读取相机角度。省略 `views` 和 `elevation`；省略 `streamMesh` 或将其设为 `"off"`。
- `encoder` 可为 `auto`（默认）、`software` 或 `nvenc` 等硬件编码器。`auto` 按目标尺寸探测硬件，不可用时回退到 `libx264`；显式硬件编码器不可用时返回 `ENCODER_UNAVAILABLE`。
- 输出为 `{id}.mp4` 或 `{id}.gif`。结果输出项包含 `kind: "video"`，并报告帧数、fps、时长、字节数、实际编码器及渲染和编码耗时。
- ffmpeg 缺失或版本过低时，`hello.video` 中的 `available` 为 `false`；视频请求在解析输入前失败。

## 进程管理器

`supervise` 管理工作进程池、队列、超时和内存上限。以下示例启动两个工作进程，每个进程使用 4 个线程，内存上限为 2048 MiB；图片任务超时为 120 秒，队列容纳 4 个等待任务：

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

| 选项            | 说明                                                                 |
| --------------- | -------------------------------------------------------------------- |
| `--workers`     | worker 进程数，最多 256；`0` 使用 `capacity` 建议值                  |
| `--threads`     | 每个 worker 的线程数；`0` 使用 `capacity` 建议值                     |
| `--timeout`     | 每个图片 job 的超时秒数；`0` 关闭                                    |
| `--video-timeout` | 每个视频 job 的超时秒数；默认 600；`0` 关闭                        |
| `--ffmpeg`      | 传给每个 worker 的外部 ffmpeg 可执行文件                             |
| `--memory`      | 每个 worker 的内存上限（MiB）；`0` 根据可用内存推导                  |
| `--queue`       | 等待队列长度；`0` 使用 `workers * 2`                                 |
| `--cache`       | 每个 worker 缓存的 scene/mesh 条数上限                               |
| `--cache-bytes` | 每个 worker 的缓存预算（估算字节）；`0` 使用该 worker 内存上限的一半 |
| `--greedy-mesh` | 在每个 worker 中启用贪心网格合并；默认关闭                           |

服务关闭或标准输入到达 EOF 时，排队和正在计算哈希的请求收到 `SHUTDOWN`，活动任务有 10 秒宽限期。每个已接收请求在 `bye` 前收到一次结果。无法安全表示的内存或超时参数会在启动工作进程前被拒绝。

## 安全边界

`serve` 和 `supervise` 要求调用方可信。输入路径、输出目录和资源包路径由调用方控制，不得将标准输入输出服务直接暴露给不可信网络客户端。

## 相关文档

- [引擎协议 v5](/zh/engine-protocol)
- [Docker](/zh/user/docker)
- [故障排查](/zh/user/troubleshooting)
- [English](/user/service)

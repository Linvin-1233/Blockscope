---
title: "CLI 命令"
description: "投影检查、相机与画质设置、图片和视频导出及内存控制参数。"
---

将 `model.litematic` 替换为投影路径，路径含空格时请加双引号。`blockscope -h` 列出常用参数，`blockscope --help` 列出全部参数，`blockscope help inspect` 查看指定子命令。

本文对应当前源码。v0.6.1 仍使用 `blockscope render model.litematic`。

## 文件校验与方块统计

```sh
blockscope validate model.litematic
blockscope stats model.litematic
blockscope inspect model.litematic --json
```

- `validate` 检查文件能否解析，列出版本、区域数、尺寸和诊断。
- `stats` 按方块状态统计数量。例如，楼梯的不同朝向会分行显示。`--json` 提供机器可读的输出。
- `inspect --json` 输出完整清单，含区域、边界、统计、诊断、输入哈希 `inputHash` 和场景哈希 `sceneHash`。`--compact` 将 JSON 清单输出到一行。

## 渲染 PNG

```sh
blockscope model.litematic
blockscope model.litematic --jar client.jar --size 4k -o textured.png
```

默认在当前目录生成 `model.png`（1024 × 1024）。若文件已存在，依次尝试 `model-2.png`、`model-3.png`，即使同时启动多个进程也不会互相覆盖。显式指定 `-o` 或 `--output` 会覆盖目标。默认自动选择本机客户端贴图，`--jar`（即 `--client-jar`）接受文件或目录。

每个 PNG 占一行，列出实际路径、宽高和文件大小。下方汇总投影尺寸、非空气方块数、实体数和材质来源。方块实体单独计数。系统支持时，还会显示进程的峰值驻留内存。文件大小和内存按十进制 KB、MB 显示。

`Time` 显示总耗时和分阶段耗时（毫秒）。`load` 包括读取投影和打开材质，`prepare` 包括场景准备，`draw` 包括绘制时按需生成的几何。单张 PNG 单独列出保存时间；多视角、分带和 DDA 的绘制与保存交错，合并为 `draw + save`。缺失的模型或贴图会在标准错误中提示。

- `-q` / `--quiet`：标准输出只列实际保存路径，每行一个。使用 `--no-file` 时不列路径。
- `--verbose`：查看三角形、后端和逐项资源诊断。默认在标准错误中汇总重复警告，如玩家皮肤不可用或告示牌缺少字体。
- `--json`：保留结构化统计，`output` 为每张图片实际写入的路径。

`--assets ./assets` 加载已解压的资源。`--resource-pack` 接受目录、ZIP 或 jar，其中的同名文件覆盖基础资源。使用相同资源参数可生成[贴图覆盖报告](/zh/user/materials)：

```sh
blockscope materials model.litematic --client-jar client.jar --json
```

### 相机角度

默认相机位于建筑西南方向，俯角为 30°。`--yaw 0` 设置正南视角。`--views` 接受多个水平角；以下示例指定相差 180° 的两个方向：

```sh
blockscope model.litematic --yaw 0 --elevation 30 --output south.png
blockscope model.litematic --views 45,225 --output view.png
```

第二条命令生成 `view-45.png` 和 `view-225.png`，不生成 `view.png`。单视角输出保留指定文件名。`--views` 最多接受 64 个角度，解析后的角度不得重复。

省略 `-o` 时，`--views 45,225` 生成 `model-yaw-45.png` 和 `model-yaw-225.png`。若任一文件已存在，整组改用下一个可用编号，如 `model-2-yaw-45.png` 和 `model-2-yaw-225.png`。`yaw` 用于区分角度和单图编号。

使用完整网格时，Blockscope 在 `--threads` 限制内分批并行渲染，按输入顺序写出图片，每批写出后释放图像缓冲。GPU 多视角渲染共用一次网格上传。

### 画质与背景

```sh
blockscope model.litematic --size 8k --ss 4
blockscope model.litematic --width 2048 --height 2048 --supersample 2 --background "#F5F5F5" --output large.png
```

| 参数 | 用法 |
| --- | --- |
| `--size` | `1080p` (1920×1080)、`1440p` (2560×1440)、`4k` (3840×2160)、`8k` (7680×4320)、正方形边长（如 `8192`）或 `800x600`。不能与 `--width` 或 `--height` 同用。 |
| `--width`、`--height` | 默认各 1024 像素，本地静态出图每边允许 33–8192。还要满足[采样上限](/zh/user/limits)。 |
| `--supersample`、`--ss` | 1–4，默认 2。数值越大，边缘越平滑，渲染越慢。输出尺寸不变。 |
| `--background` | PNG 默认 `transparent`。颜色写成 `"#RRGGBB"` 或 `"#RRGGBBAA"`，引号能避免 shell 把 `#` 当注释。 |
| `--lighting` | 默认 `simple-ao-v1`，在方块交界处加深颜色。改用 `flat-v1` 可关闭环境光遮蔽。 |
| `--texture-filter` | `nearest` 保留像素边缘，默认使用此项；`linear` 在相邻像素间插值。 |
| `--sphere-fit` | 按包围球取景。相机绕建筑旋转时，画面不会随建筑轮廓的宽窄反复缩放。 |

### 终端预览

```sh
blockscope model.litematic -t --no-file
blockscope model.litematic -t --terminal-protocol kitty
```

`-t` 启用终端显示，`--no-file` 跳过 PNG。旧别名 `preview` 和 `term` 仍可用。

图像默认按终端窗口大小缩放。`--terminal-width` 和 `--terminal-height` 分别指定字符列数和行数。`--terminal-protocol` 默认为 `auto`，可选 `kitty`、`iterm2`、`sixel` 或 `halfblocks`。

在 `tmux` 或 `screen` 中，自动检测选择半块字符。启用图形透传后，可显式指定其他协议。重定向到日志会记录图形转义序列，而不是图片。与 `--json` 合用时，图像写入标准错误，标准输出仅保留 JSON。

## 导出 OBJ 或 PLY

```sh
blockscope mesh model.litematic --obj out.obj
blockscope mesh model.litematic --ply out.ply
```

PLY 支持顶点颜色。两种格式均不包含游戏贴图和材质；带贴图的图片需使用 `blockscope FILE` 生成。

## 导出 MP4 或 GIF

视频导出需要 ffmpeg 4.4 或更新版本。运行 `ffmpeg -version` 可检查版本；程序不在 `PATH` 中时，使用 `--ffmpeg` 指定可执行文件路径。

```sh
blockscope animate model.litematic --keyframe 0:45:30 --keyframe 6:405:30 --sphere-fit --output orbit.mp4
blockscope animate model.litematic --keyframe 0:45:30 --keyframe 4:405:30 --background transparent --output orbit.gif
```

`--keyframe` 的格式为 `时间（秒）:水平角（度）:俯仰角（度）`。第一条命令使相机在 6 秒内从 45° 转到 405°，完成一周旋转。若终点设为 45°，则不会产生旋转。

MP4 使用 H.264，宽高必须是偶数，背景必须不透明。视频默认背景为黑色。GIF 可以用透明背景，但像素只能全透明或完全不透明。

| 参数 | 用法 |
| --- | --- |
| `--output`、`--format` | 默认写入 `animate.mp4`。通常由扩展名决定格式，也可指定 `--format mp4` 或 `--format gif`。 |
| `--keyframe` | 每个关键帧写一次，时间从非负数开始，严格递增。用它控制相机，不要再传 `--yaw`、`--elevation` 或 `--views`。 |
| `--duration` | 单位为秒，默认取最后一个关键帧的时间。延长时长后，相机会停在最后一个位置。 |
| `--fps` | 每秒 1–60 帧。MP4 默认 30，GIF 默认 15。 |
| `--no-loop` | 关闭循环，末尾多采样一帧。例如 6 秒、30 帧/秒的片段从 180 帧变为 181 帧。 |
| `--easing` | 默认 `linear` 匀速插值。`smooth` 让相机在关键帧附近减速。 |
| `--quality` | 可选 `low`、`medium`（默认）或 `high`。 |
| `--json` | 输出视频报告。使用 GPU 渲染时，`gpuStages` 汇总各阶段耗时。 |

默认限制为 60 秒、1,800 帧，两项必须同时满足。`animate` 不接受 `--stream-mesh`。

`--backend` 选择每帧的渲染后端，`--encoder` 独立选择 MP4 编码器。CPU 渲染可配合 GPU 编码，GPU 渲染也可配合软件编码。

默认 `--encoder auto` 按输出尺寸探测硬件编码器，不可用时回退到 libx264。`software` 强制使用 libx264。显式指定 `nvenc`、`qsv`、`amf`、`videotoolbox` 或 `vaapi` 时，若该编码器无法处理任务，命令返回 `ENCODER_UNAVAILABLE`。

## 实体和告示牌文字

`blockscope FILE`、`mesh`、`animate`、`bench` 和 `materials` 默认包含普通实体和方块实体细节。`--no-entities` 隐藏普通实体，但保留告示牌文字。

| 参数 | 影响 |
| --- | --- |
| `--no-entities` | 隐藏普通实体和附属物，不影响告示牌文字。 |
| `--no-block-entity-details` | 隐藏依赖方块实体数据的细节，例如文字，保留基础模型。 |
| `--ignore-block-entity-nbt` | 解析时跳过方块实体数据，文字也随之丢失。列表被截断时仍会报错。 |

前两个开关相互独立，也用于设置 `serve` 和 `supervise` 的请求默认值。版本化的 `renderReport` 记录实际开关、渲染范围、统计、诊断和后端，不包含原始 NBT 或贴图像素。

## 内存控制

`blockscope capacity --json` 输出可用 CPU、内存及建议的进程数、线程数。`blockscope bench model.litematic` 分别测量解析、网格构建、渲染和 PNG 编码耗时。

### 网格内存

```sh
blockscope model.litematic --stream-mesh --threads 4 --output large.png
```

`--stream-mesh` 分批构建和渲染网格，默认为 `auto`，不带值表示 `on`；`off` 保留完整网格。

`mesh --greedy-mesh` 合并材质和光照相同的共面单位面。`blockscope FILE` 和 `bench` 兼容此参数，保留原始面以保持像素一致。`--quantize-mesh` 将流体和植物顶点对齐到 1/1440 格，以减少内存占用，但可能改变边缘像素。两项默认均关闭。

`--threads 0` 使用可用并行度，最多 256 个线程。多个任务同时运行时，可减少每个任务的线程数。

CLI 和服务端均流式处理方块、实体和告示牌文字，外伸模型及场景范围以外的实体都会计入取景。使用 `auto` 或 `on` 时，渲染失败不会用完整网格重试。

### 像素缓冲内存

```sh
blockscope model.litematic --backend cpu --band-rows 64 --output bands.png
```

`--band-rows 64` 将像素缓冲限制为 64 行输出及其超采样数据。带高范围为 1 至输出图像高度。CPU 分带输出与整帧输出的 PNG 逐字节相同，并保留告示牌文字，包括仅有 `Text2`、`Text3` 或 `Text4` 的旧版告示牌。

较小的行带可能增加磁盘读写，几何数据也可能需要临时存储。编码器在目标文件旁写入临时 PNG，完成后才替换目标文件。

`--band-rows` 仅适用于 CPU 或 DDA 的单视角 PNG，不兼容终端显示、`--no-file` 和多视角。`--stream-mesh` 独立控制网格。

`--force-limits` 仅适用于可信文件。放宽[资源限制](/zh/user/limits)可能耗尽内存。

## 后端选择

默认的 `--backend auto` 通常使用 CPU 渲染小场景。只有硬件适配器可用、坐标精度符合要求、预计显存占用不超过 60%，且成本模型预测 GPU 更快时，才选择 GPU。没有 GPU 支持时，`auto` 使用 CPU，显式指定 `gpu` 则返回 `BACKEND_UNAVAILABLE`。

比较 PNG 字节时，应固定程序版本、输入和资源，并使用 `--backend cpu --precision exact`。默认 `exact` 模式在能够无损恢复紧凑局部坐标时，以双精度投影半透明面；其他面保留紧凑屏幕坐标。

`--precision fast` 使用单精度存储屏幕坐标以减少内存占用，但可能改变边缘覆盖和最近邻采样结果。GPU 后端忽略该选项，其输出也可能随驱动变化。

### 实验性 DDA 后端

```sh
blockscope model.litematic --backend dda --output experimental.png --json
```

DDA 在 CPU 上执行射线遍历，在每个采样点合成方块、实体、物品和告示牌文字，使用与 CPU 光栅渲染相同的贴图和字体。两条路径对重合轴对齐面使用相同深度，但 DDA 在每个采样点按深度排序透明面，因此交叠处的颜色可能不同。需要替换基础方块几何的场景返回 `DDA_REPLACEMENT_UNSUPPORTED`，应使用 `--backend cpu`。

DDA 仅输出单视角 PNG，每带 64 行；图像不足 64 行时取整图高度。必须保留 `--precision exact` 和 `--stream-mesh auto`，不支持终端显示、贪心合并、顶点量化，以及将流式网格显式设为 `on` 或 `off`。

JSON 报告包含实际后端、带高、射线数、跳过的区段和内存峰值。`supplementalGeometry` 为 `true` 表示至少生成了一个补充四边形，即使其被遮挡。仅有空箱子的方块实体记录时，该值为 `false`。

### 自动选择

默认策略为 `--auto-policy existing`。`--auto-policy cost` 报告渲染路径并应用像素缓冲预算，要求使用 `--backend auto`、单张 PNG 输出，且不得指定终端选项或 `--band-rows`。

```sh
blockscope model.litematic --auto-policy cost --width 768 --height 768 --supersample 1 --threads 4 --output scene.png --json
blockscope model.litematic --auto-policy cost --width 1024 --height 1024 --supersample 1 --pixel-budget-mib 4 --output bands.png
```

第一条命令将渲染统计写入标准输出。成功后，标准错误包含一条以 `auto-decision ` 开头的 JSON 记录。`executed` 表示实际渲染路径，顶层 `recommendation` 与其一致。`decisionUs` 仅记录后端选择耗时，单位为微秒，不包含渲染耗时。

诊断 `schemaVersion: 2` 将 `cpuMs`、`ddaMs` 和 `predictedSavingMs` 放在 `dda.reference` 下，而不是直接放在 `dda` 下。这些值描述[历史测试](/zh/performance)参考机的模型估值，不预测当前主机耗时。策略不检查处理器型号。无论 `dda.reference.recommendation` 取何值，只有 `--backend dda` 会运行 DDA。

参考对比适用于与历史测试薄板相近的场景：约 2050 × 2562 格、厚两格，使用内置颜色、默认相机、4 个工作线程和 1 倍采样。符合条件时，`dda.reason` 为 `reference-only`；否则 `dda.reference` 为 `null`，`dda.reason` 说明不匹配的原因。

第二条命令将 CPU 光栅像素缓冲限制为 4 MiB。按示例尺寸和采样倍数，每带容纳 128 行。`--pixel-budget-mib` 接受正整数，且要求 `--auto-policy cost`。预算不包括场景、网格、贴图、编码器和临时文件。

整帧能够放入预算时，使用常规后端选择策略；否则使用 CPU 分带。预算不足以容纳一行时，命令失败且不替换已有输出。

## 终端输出和退出码

直接运行 `blockscope` 会显示简短帮助并退出。`--color` 可放在子命令前后：默认 `auto` 只在终端着色，并遵守 `NO_COLOR`；`always` 强制着色，`never` 关闭颜色。`--json` 不含颜色控制符。

`blockscope FILE`、`bench`、`mesh` 和 `materials` 的进度写到标准错误。标准错误不是终端、启用 `--json`、设置 `CI` 或 `NO_COLOR`、使用 `--color never` 时，不显示进度。

退出码 `0` 表示成功，`1` 表示内部错误，`2` 表示输入无效、解析失败或资源超限。

[服务模式](/zh/user/service) · [故障排查](/zh/user/troubleshooting) · [English](/user/cli)

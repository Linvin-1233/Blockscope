---
title: "故障排查"
description: "渲染、资源、资源限制及服务模式故障的诊断与处理。"
---

## 参数可用性

```sh
blockscope --version
blockscope render --help
```

[发布包与源码版](/zh/user/features)可能显示相同的版本号。分带输出、实体开关和 DDA 等源码版功能应通过帮助中的 `--band-rows`、`--no-entities` 或 `dda` 确认可用性。

运行源码构建时，应直接指定 `target/release/blockscope`，Windows 下为 `target\release\blockscope.exe`，避免调用 `PATH` 中的旧版程序。

## 文件解析与几何缺失

```sh
blockscope validate model.litematic
blockscope inspect model.litematic --json
```

出现 `INVALID_NBT` 或 `INVALID_LITEMATIC` 时，应检查文件完整性及 `.litematic` 版本是否受支持。解析成功但几何缺失时，检查 `inspect` 的 `regions` 和 `diagnostics`，定位区域重叠、元数据不符，以及被跳过的实体或刻更新。

`blockscope stats model.litematic --json` 输出方块数量，同一种方块的不同状态分别计数。

## 纯色显示与贴图缺失

未提供资源参数时，纯色显示为预期结果。排查资源问题时，使用与投影所用游戏版本相符的客户端 jar，并移除自定义资源包：

```sh
blockscope render model.litematic --client-jar client.jar --output vanilla.png
blockscope materials model.litematic --client-jar client.jar --json
```

`ASSET_SOURCE_REQUIRED` 表示 `materials` 没有可检查的资源来源，需传入 `--client-jar`、`--assets` 或包含所需资源的 `--resource-pack`。客户端 jar 版本不符或叠加资源包不完整均可能导致贴图缺失。若仅自定义资源包渲染异常，可按[材质与资源包](/zh/user/materials)比较两种结果。

源码版支持普通告示牌文字。文字缺失时，检查字体资源，并移除 `--ignore-block-entity-nbt` 或 `--no-block-entity-details`。`--no-entities` 不会隐藏告示牌文字。

## 资源限制与渲染耗时

`blockscope capacity --json` 报告可用资源。诊断时应降低并发，以低分辨率、低采样的单视角输出作为基线，再调整分辨率和并发数：

```sh
blockscope render model.litematic --width 512 --height 512 --supersample 1 --output small.png
```

降低分辨率可减少像素缓冲，不会减小网格。处理方法按错误码区分：

| 错误码 | 处理方法 |
| --- | --- |
| `INPUT_TOO_LARGE` | 检查文件完整性、输入大小及解压后数据大小。分辨率不会改变输入大小。 |
| `OUTPUT_TOO_LARGE` | 检查宽高和[采样点数](/zh/user/limits)。输出 4096 × 4096 的 PNG 时使用 `--supersample 1`。像素预算不足以容纳一行时，提高 `--pixel-budget-mib` 或减小宽度。 |
| `MESH_LIMIT_EXCEEDED`、`PAGE_LIMIT_EXCEEDED`、`ENTITY_MESH_LIMIT` | 拆分投影。`--greedy-mesh` 可减少共面重复方块几何。 |
| `INVALID_RENDER_OPTIONS: threads` | `--threads` 或请求的 `threads` 不得超过 256。 |
| `BACKEND_UNAVAILABLE` | 使用 `--backend auto` 或 `--backend cpu`。使用 GPU 时需检查构建支持、驱动和硬件。 |
| `DDA_REPLACEMENT_UNSUPPORTED` | 场景需要替换基础方块几何，应使用 `--backend cpu`。 |

输入或方块网格超限时，仅对可信且内存充足的输入考虑 `--force-limits`。此选项不会取消所有[资源限制](/zh/user/limits)。

## MP4 与 GIF 导出失败

- `FFMPEG_NOT_FOUND` 或 `FFMPEG_VERSION_UNSUPPORTED`：运行 `ffmpeg -version`，确认版本为 4.4 或更新版本。将 ffmpeg 加入 `PATH`，或通过 `animate`、`serve`、`supervise` 的 `--ffmpeg` 指定可执行文件路径。
- `ENCODER_UNAVAILABLE`：指定的硬件编码器未编译、不可用或不支持当前尺寸。MP4 可使用 `--encoder auto` 或 `--encoder software`。
- `ANIMATION_INVALID`：检查关键帧时间是否严格递增、时长是否覆盖最后一个关键帧、帧率是否在 1–60 范围内。MP4 要求宽高为偶数且背景不透明。

## 服务响应与输出文件

未收到 `hello` 时，检查工作进程的标准错误、启动参数和资源路径。收到 `hello` 但没有结果时，检查请求是否以换行结束、输入和输出路径是否为绝对路径，以及容器或服务用户是否具有 `outputDir` 写入权限。

收到 `STREAM_MESH_UNSUPPORTED` 时，需使用 `"streamMesh": "off"` 保留实体和文字。请求示例见[服务模式](/zh/user/service)。

## 诊断命令

```bash
blockscope validate model.litematic
blockscope inspect model.litematic --json
blockscope stats model.litematic --json
blockscope materials model.litematic --client-jar client.jar --json
blockscope capacity --json
```

这些命令分别检查文件有效性、清单、方块数量、资源覆盖及可用容量。视频导出还要求 `ffmpeg -version` 显示 4.4 或更新版本。

## 问题报告

提交 [Issue](https://github.com/Linvin-1233/Blockscope/issues) 时，应包含：

- 操作系统、安装方式和 `blockscope --version`。
- 源码构建使用的 Rust 版本和提交号。
- 完整命令或协议请求，并移除私人路径和敏感信息。
- 实际结果与预期结果。
- 错误码及相关标准错误输出。
- 条件允许时，提供可共享且能够复现问题的最小合成样例。

安全问题应通过维护者的 GitHub 资料页私下联系，不在公开 Issue 中披露敏感细节。

## 相关文档

- [限制与安全](/zh/user/limits)
- [服务模式](/zh/user/service)
- [English](/user/troubleshooting)

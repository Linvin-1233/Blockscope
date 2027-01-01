---
title: "功能与限制"
description: "发布版功能、资源要求、实验性后端与 GPU 渲染库会话。"
---

Blockscope 在 Windows、Linux 和 macOS 上读取 `.litematic` v1–v7 文件，渲染已保存的数据，不运行游戏模拟。红石线按保存的信号强度着色，电路状态不会继续更新。

## 发布包功能

| 任务 | 命令 |
| --- | --- |
| 检查文件能否读取，查看尺寸、区域和诊断 | `validate` 输出摘要，`inspect --json` 输出详情、输入哈希和场景哈希 |
| 清点方块 | `stats` 按方块状态统计，同种方块的不同朝向会分开计数 |
| 生成透明背景的正交图，或在终端预览 | `blockscope FILE` 可调角度、光照和超采样，也可一次输出多个视角 |
| 检查哪些方块找不到贴图 | `materials` 列出资源包覆盖情况 |
| 导出三维模型 | `mesh` 导出 OBJ 或带顶点颜色的 PLY，不打包游戏贴图 |
| 导出环绕建筑的视频 | `animate` 按关键帧移动相机，调用 ffmpeg 4.4 或更新版本导出 MP4 或 GIF |

命令用法见[命令参考](/zh/user/cli)。[服务模式](/zh/user/service)接收连续的图片或视频任务。独立的 [Cloudflare Workers 适配器](/zh/user/cloudflare-workers)需从源码构建并部署，不作为 CLI 发布二进制分发。它使用 CPU，默认返回 PNG，也可单独返回 JSON 报告。

## 资源要求与显示差异

投影不包含客户端资源。未指定资源时，渲染器使用内置形状和颜色表示常见方块、楼梯和流体。[客户端 jar 或资源包](/zh/user/materials)提供方块状态对应的模型和贴图，包括箱盖、锁扣和半透明玻璃等细节。

草、树叶和水使用固定的平原颜色，不随生物群系变化。动画贴图只取首帧。光照可选 `flat-v1` 或带环境光遮蔽的 `simple-ao-v1`，不支持实时阴影、完整光照传播、泛光或多级渐远纹理。

## v0.6.1 功能

- **实体和文字**：渲染受支持的生物、盔甲架、物品展示框，以及立式和墙式告示牌文字。具体外观取决于保存的数据、模型、贴图和字体。相机可以移动，实体保持静态姿势。
- **实验性 DDA**：使用 CPU 射线遍历生成单视角 PNG，仅在显式指定 `--backend dda` 时启用，`auto` 不会选择 DDA。它可将受支持的实体、物品和告示牌文字与方块合成，但需要替换基础方块几何的场景须使用 CPU 光栅渲染。限制见 [CLI 参数](/zh/user/cli#实验性-dda-后端)。
- **自动选后端与内存预算**：默认 `--auto-policy existing` 在 CPU 和 GPU 光栅器之间选择。显式启用 `--auto-policy cost` 可获取执行路径诊断，并通过 `--pixel-budget-mib` 在整帧像素缓冲超出预算时选择 CPU 分带。手动 `--band-rows` 也可减少单视角 PNG 的像素内存。场景、网格、贴图、编码器和临时文件不计入该像素预算。历史 DDA 估值不影响后端选择，也不预测当前主机性能。
- **GPU 3D 渲染库会话**：`gpu` feature 提供可复用的渲染会话，包括通过分页几何驻留支持相机视角变化的 `PageResidencySession`。仓库的[诊断示例](/zh/performance-interactive)可测量无需逐帧编码 PNG 的完整帧。这些是库 API 和示例，不是 `blockscope view` 命令或已发布的独立桌面客户端；需要从源码集成 GPU 支持，并具备可用硬件和驱动。

本版服务使用**协议 v6**，PNG 默认使用流式网格，并保留 v5 的请求内容开关和 `renderReport`。升级前请检查 `hello.protocolVersion` 并参阅[迁移说明](/zh/engine-protocol)。

## GPU 支持与可复现性

GPU 不是必需条件。`blockscope FILE` 默认使用 `--backend auto`。Windows、macOS 和 Linux GNU 发布包支持离屏 GPU 渲染；Linux musl 和 WebAssembly 版本仅支持 CPU。

不同显卡和驱动的输出像素可能不同。比较 PNG 字节时，应固定程序版本、输入和资源，并使用 `--backend cpu --precision exact`。

[限制与安全](/zh/user/limits) · [English](/user/features)

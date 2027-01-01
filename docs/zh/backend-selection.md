---
title: "后端选择与单图计时"
description: "实际后端字段、CPU/GPU 自动选择规则、计时语义与显存预算计算。"
---

自动后端选择使用固定成本模型，不会在运行主机上测量 CPU 与 GPU 性能。独立显卡不保证启用 GPU 渲染：单视角冷启动任务的可用线程数达到 8 时，默认策略跳过适配器探测，选择 CPU，以避免估算的 GPU 初始化开销。

## 后端字段与计时

```sh
blockscope model.litematic --backend auto --output view.png --json
```

单张 PNG 的结果通过 `backendUsed` 报告实际后端；多视角数组中的每项及 `serve` 结果通过 `statistics.backendUsed` 报告。请求中的 `backend` 指定选择策略，不表示实际执行的渲染器。

比较后端时，输入、资源和图像设置必须一致。GPU 命令需要[启用 GPU 的构建](/zh/deployment)和可用驱动。

```sh
blockscope bench model.litematic --backend cpu --threads 4 --iterations 5 --json
blockscope bench model.litematic --backend gpu --threads 4 --iterations 5 --json
```

`bench` 只解析一次文件（`parseMs`），准备好材质和取景范围后，每轮按 `blockscope FILE` 的默认路径流式构网、渲染并在内存中编码 PNG。`totalMs` 统计每轮构网、渲染（`renderMs`）和编码（`pngMs`）的耗时之和，不含一次性准备、进程启动和写文件。`meshMs` 包括解析后的准备时间和每轮构网耗时中位数，不要再加到 `totalMs` 上。`backend` 和 `mesh` 对应最后一轮。未保留完整网格，`meshBytes` 为 0；进程峰值内存见 `peakRssBytes`（若可用）。

默认原生 CPU 全帧流式静图的 `meshMs` 包含一次性准备。每个视角的索引构建、走访或逐页投影、统计及图像合成均计入 `renderMs`。 `mesh` 的方块计数按覆盖后的非空气格统计，详见[网格与几何](/zh/mesh-geometry)。

第一轮可能包含 GPU 初始化。每张图单独启动进程的场景应测量整个 `blockscope FILE` 命令，以包含进程启动和文件输出。重复请求应测量[服务延迟](/zh/performance-preview)，连续相机运动应测量[交互帧耗时](/zh/performance-interactive)。

## 默认选择策略

`--backend auto` 在 CPU 和 GPU 光栅器之间选择。需要面向相机的模型（billboard）或仅 CPU 支持的实体纹理通道时，直接使用 CPU，不进行成本比较。其余网格按以下规则选择：

1. 四边形不足 10,000，或满足上述单视角冷启动条件时，选择 CPU。完整网格使用实际计数；流式网格由 CLI 最多抽取 32 页估算。
2. 构建不含 GPU 支持、没有硬件适配器、单精度坐标不安全，或预计占用超出显存工作预算时，选择 CPU。
3. 仅当 GPU 预计耗时小于 CPU 预计耗时的 95% 时，选择 GPU。

下式来自 `crates/render/src/rasterizer/policy.rs`，单位为微秒。`Q` 是四边形数，`P` 是单视角的内部像素数（宽 × 高 × 超采样倍数²），`V` 是本次决策的视角数。线程预算按视角平分，向下取整，每个视角至少算一个线程。

```text
T = max(1, floor(threads / V))
CPU = (0.085 × Q + 0.0025 × P) × (12 / T)^0.35 × V
GPU = setup + (0.045 × Q + 0.0001 × P) × V
```

GPU 上下文未初始化时，`setup` 为 200,000；已初始化时为 3,000。流式路径将整个 GPU 估值乘以 1.10。CPU 系数以一台 12 线程机器为基准，GPU 系数同样固定，更换显卡不会自动重新校准。

固定模型不保证选中较快后端。历史测量在修订 `9565785` 上使用稠密场景、2 线程、384 × 384、1 倍采样；每种配置运行三次，`auto` 选择 GPU 的中位数为 28.564 秒，显式 CPU 为 22.185 秒。`tasks/existing-auto-validation-results.md` 记录了该次测量的输入和条件，结果不构成对其他主机的预测。

## 显存预算计算

默认工作预算是估计显存总量的 60%，不是驱动报告的当前空闲量，也不会预留这块显存。`crates/render/src/rasterizer/gpu/budget.rs` 按以下方式取总量：

- Windows 用 DXGI 的专用显存。先匹配厂商和设备 ID，匹配不到再比名称；同一条件匹配多张卡时取最大值。
- Linux 读取 `/sys/class/drm/*/device/mem_info_vram_total`，取所有可读值中的最大值。多卡机器上，这个数可能来自另一张卡。
- 没有可用读数时，独显按 2 GiB 估算，其他设备按 1 GiB 估算。

估算偏大时，可在启动进程前将 `BLOCKSCOPE_GPU_VRAM_BYTES` 设为正整数，单位为**字节**。该值替代显存总量，工作预算仍取其 60%。例如，`4294967296` 表示 4 GiB 总量，对应约 2.4 GiB 工作预算。此设置不选择适配器，也不增加可用显存。

## `cost` 诊断和 DDA

v0.6.1 的 `render --auto-policy cost` 在标准错误输出一行 `auto-decision`，顶层 `executed` 标识实际执行路径。指定 `--pixel-budget-mib` 时，策略可按像素缓冲预算选择 CPU 分带绘制。默认仍为 `--auto-policy existing`，两种策略均不会自动选择实验性 DDA 后端。

诊断模式第 2 版的 `dda.reference` 仅用于对照[贡献者的薄板场景历史实验](/zh/performance#分层-dda)。不符合实验条件时，该字段为 `null`。其中的估算与建议不描述运行主机，也不影响顶层建议。只有显式指定 `--backend dda` 才会运行 DDA，限制见 [CLI 参数](/zh/user/cli)。

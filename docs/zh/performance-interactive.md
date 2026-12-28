---
title: "交互帧耗时"
description: "测量转动视角时的完整帧，分清 CPU 提交、GPU 执行、页面上传和读回的代价。"
---

交互渲染复用预先准备的几何数据，无需逐帧回读到 CPU 或编码 PNG。完整帧计时包含 CPU 提交、数据上传、绘制及等待 GPU 完成；阶段计时用于区分各项开销。PNG 请求采用独立的[单图计时方法](/zh/backend-selection)。

## 相机路径测量

以下示例在支持 GPU 的开发环境中运行，工作目录为仓库根目录。参数需指定投影文件和客户端 jar。示例放宽了解析和网格限制，允许主机端几何数据最多占用 16 GiB，因此仅适用于可信输入。

```sh
cargo run --release -p blockscope-cli --features gpu --example residency_profile -- model.litematic client.jar 60 0 512
cargo run --release -p blockscope-cli --features gpu --example residency_profile -- model.litematic client.jar 60 1 512
```

末尾三个参数依次为采样帧数、GPU 计时开关和请求的几何缓存上限（MiB）。第一轮用于比较完整帧耗时；第二轮请求 GPU 时间戳，会增加同步等待，仅用于开销分析。追加 PNG 文件名可保存最后一帧；回读和文件输出均位于采样窗口之外。

示例使用 1280 × 720、1 倍采样和球形取景。主机端几何数据准备完成后，相机保持静止，直至驻留页数连续五帧未增加，随后丢弃五个预热帧。默认偏航角从 45° 开始，每帧增加 2°，每 24 帧重复。每帧均等待 GPU 完成；存在缺页时测试失败，避免将不完整帧计为低延迟样本。

## 报告字段

计时字段以微秒为单位，报告中位数 `p50` 和第 95 百分位 `p95`。60 Hz 的帧预算约为 16,667 微秒，可与 `frameUs.p95` 比较。测试不包含窗口事件、交换链呈现或显示器延迟。

| 字段 | 说明 |
| --- | --- |
| `frameUs` | 从开始绘制到 GPU 完成。包含 CPU 提交时间，不含文件解析和预先建网格 |
| `submitUs` | 从开始绘制到提交函数返回。中途也可能等待 GPU |
| `gpuTimeSource`、`gpuFrameUs` | 先确认时间戳是否可用。GPU 队列区间可能含等待上传的空档，不等于着色器执行时间 |
| `budgetBytes`、`ramBytes` | 实际 GPU 几何预算和主机端几何占用，不是整张显卡或整个进程的内存用量 |
| `uploadBytes` | 每帧流式几何与缓存上传的字节数。它不是总线带宽测量 |
| `resident`、`missing` | 最后一帧的驻留页数和缺页数。不常驻的几何也可以在当帧上传并画完 |

`frameUs` 已包含 `submitUs`，两者相加会重复统计提交时间。对于与角度相关的延迟，可设置 `BLOCKSCOPE_RESIDENCY_UPLOADS=1`，分析 `uploadDiagnostics` 中偏航角、重复上传字节数和重新加载次数的关联。缓存对比需固定相机路径和采样数，每次仅调整一个参数。

## 请求预算与实际缓存预算

`PageResidencySession` 从[显存工作预算](/zh/backend-selection)中扣除渲染目标、回读缓冲区、纹理图集等固定开销，并为驱动和暂存保留工作预算的 40%。`budgetBytes` 为剩余量与调用方上限中的较小值。缓存按需增长；最小分配类别也无法容纳时，会话创建失败。

以下三个参数来自特定工作负载，不随显卡或投影文件自动重新校准：

- 40% 余量来自一张 4 GB 显卡上对 `000001` 的实验，仅适用于分页驻留，不是普通 PNG 渲染预算的额外扣减项。
- 每页每层 36,864 个紧凑四边形的上限来自 `000001` 的 128 页样本。超过上限时，该页对应图层使用完整记录，不丢弃几何。
- 默认 16 个深度分组来自 `000001` 的 720p 实验。不透明候选数据不足 128 MiB 时跳过遮挡探测。`BLOCKSCOPE_RESIDENCY_DEPTH_BANDS` 调整分组数；`BLOCKSCOPE_RESIDENCY_PROBES=0` 禁用探测，用于对照测量。该参数与 PNG 的 `--band-rows` 独立。

代码入口是 `crates/cli/examples/residency_profile.rs`。早期实验分别记录了[交互几何与剔除](/zh/performance-geometry-history)和[页面驻留](/zh/performance-interactive-history)。另见[窗口输入与呈现](https://github.com/Linvin-1233/Blockscope/blob/main/docs/interactive-latency-results.md)和[完整帧测试](https://github.com/Linvin-1233/Blockscope/blob/main/docs/residency-framerate-results.md)。

---
title: "交互帧耗时"
description: "测量转动视角时的完整帧，分清 CPU 提交、GPU 执行、页面上传和读回的代价。"
---

交互渲染复用预先准备的几何数据，无需逐帧回读到 CPU 或编码 PNG。完整帧计时包含 CPU 提交、数据上传、绘制及等待 GPU 完成；阶段计时用于区分各项开销。PNG 请求采用独立的[单图计时方法](/zh/backend-selection)。

## 打开 GPU 查看器

一般查看器应保留方块实体 NBT，用原始 `MaterialSet` 准备场景。这样才能加载告示牌字体、实体纹理与替换方块模型，并在同一个深度和透明混合流程内绘制。

```rust
let source = NavigationScene::new(&scene, &materials, limits)?;
let mut session = source.open(&camera)?;
let mut presenter = session.create_presenter(window.clone(), width, height)?;
presenter.use_fifo();
session.present(&mut presenter, &camera)?;
```

检查 `session.mode()`、`source.content_warnings()` 和 `source.report()`。`missing_pages` 只统计缺页；即使为零，也可能有缺失资源或尚不支持的效果。GPU 一起追踪方块和实体斜面。合并后的索引放不下时打开失败，单条射线或整帧超过工作量预算时绘制报错。静态 Glowing 轮廓缺少队伍与查看器上下文，保留表面并报告诊断。

窗口小于或等于两倍留白时暂停，恢复后重新绘制。任一边超过 4096 像素时，查看器按比例限制内部尺寸，再放大到窗口。离屏输出要求尺寸有效且留白后仍有绘制空间。

以下低层接口只适用于无需额外几何的方块场景。若有实体或动态方块实体细节，`new_navigation` 会提示改用 `NavigationScene`。

启用 `gpu` feature 后，可在解析投影时用后台线程调用 `PageResidencySession::warm_up_gpu()`，会话会复用设备。用同一场景和材质快照创建 `PageMesher`，每种输出尺寸开一个会话：

```rust
let mut session = PageResidencySession::new_navigation(
    mesher, &scene, &camera, Some(snapshot.textures()), 16_384, 1 << 30, 32,
)?;
let cell_size = session.navigation_cell_size();
let stats = session.render_frame_no_readback(&camera)?;
```

`Some(1)` 表示按方块模型追踪光线。更大的值表示索引超限时切换到低细节总览，数值是每格边长的方块数；每个占用格用一种不透明代表色显示。`None` 表示回退到分页光栅化，保留上一张完整画面直到 `missing_pages` 为零，或调用 `refine_preview_frame` 分批生成静帧。需要严格网格输出时使用 `PageResidencySession::new`。光线画面与 CPU Exact 在半透明表面、纹理边界和轮廓处仍可能不同。

窗口用 `session.create_presenter` 创建一次呈现器，重绘时调用 `presenter.present_frame(&mut session, &camera)`。拖动与松开后保持相同调用，光线模式无需准备 RAM 网格。要复制当前画面请用 `session.readback_frame()`；`render_frame` 会重新绘制网格。输出尺寸、超采样、光照或场景改变时重新创建会话。

Windows 上在首次调用 GPU 前设置 `BLOCKSCOPE_DRAG_DX12=1` 可优先尝试 Direct3D 12，取消该变量则按默认顺序选卡。设备在进程内共享，初始化失败会自动回到默认后端。快速启动实测使用放在测试目录内的 Microsoft DXC 1.8.2505.1。查看器若随附 DXC，需自行提供配套运行库和许可，渲染库不会安装它们。请按实际发布的编译器和显卡复测。

若 `VK_LOADER_DEBUG=all` 显示 `vulkan_dzn.dll` 的 `vkEnumeratePhysicalDevices` 反复耗时失败，且已确认有原生 Vulkan 驱动，启动器可以**仅为查看器子进程**排除此转换驱动：

```rust
let mut viewer = std::process::Command::new(viewer_path);
if cfg!(windows) && skip_dzn && std::env::var_os("VK_LOADER_DRIVERS_DISABLE").is_none() {
    viewer.env("VK_LOADER_DRIVERS_DISABLE", "dzn_icd*");
}
let child = viewer.spawn()?;
```

`skip_dzn` 默认关闭，其他机器可能只有这一种驱动。高完整性进程会被加载器忽略这项设置。由启动器在创建进程前指定，渲染库不会自行改写进程环境。计时时关闭诊断日志。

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

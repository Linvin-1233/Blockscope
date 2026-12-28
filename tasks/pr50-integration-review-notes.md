# PR #50 整合评估与 GPU 复核记录

日期：2026-12-28。用途：开发评审归档，不属于公开技术文档或通用性能基准。以下内容从 docs 的日期报告迁移，保留原始比较范围、测量数据与归因限制。原始产物仅保存在本地忽略目录。

## 中文记录

### 5. PR #50：先比较版本，再选择性整合

#### 三版本筛选

对照包含远程 `main`（`2d3a035`）、PR（`ded3a59`）和本地 `d152bb4` 加冻结未提交源码。129 条运行记录均成功，GPU 缺页为零、有效预算一致，但 PR 的真实场景 PNG 与另两个版本不同。因此，这组数据用于筛选候选，不能作为等画质加速证明，也不支持整体替换本地 GPU 实现。

#### 整合范围和行为约束

最终仅提取已引用调色板的准备与查询优化，以及基于已完成批次深度的保守 CPU 投影拒绝。保留公开状态 ID、未使用模型和颜色的查询行为、本地墙体与模型语义、协议 v5、默认完整网格缓存、PNG 字节和逻辑像素计数。

GPU 子目录 77 个源文件逐字节不变。GPU 基准在主机几何准备完成后开始计帧；CPU 跨批深度拒绝不在 GPU 绘制路径执行。但源码未变并不能证明运行帧时绝无变化。

#### 整合前后结果

基线是紧邻整合前冻结的本地构建，不是远程 `main`，也不是 R3 或 R9 的历史数值。小场景交替运行，完整 CPU 与 GPU 场景每版各运行一次。

| 测量项 | 每个构建的样本 | 改动前 | 改动后 |
| --- | --- | ---: | ---: |
| CPU，裁剪场景 | 5 次，中位数 | 2,216 ms | 1,896 ms |
| CPU，混合小场景 | 5 次，中位数 | 386 ms | 405 ms |
| CPU，完整场景 4K | 1 次 | 14,191 ms | 13,466 ms |
| 服务，默认缓存，后续请求 | 3 个进程，各取后 2 次，中位数 | 455 ms | 333 ms |
| 服务，强制流式，后续请求 | 3 个进程，各取后 2 次，中位数 | 1,344 ms | 1,428 ms |
| GPU 路径，完整场景，端到端帧耗时 | 1 轮 60 帧，p50 | 15.337 ms | 16.942 ms |

前五行是进程或请求墙钟时间，最后一行是 `frameUs` 的 p50。重复的强制流式请求仍会重建网格，不能归为缓存命中。CPU 裁剪与缓存请求更快，混合小场景与强制流式更慢，部分运行范围重叠。该整合没有建立所有工作负载均受益的结论。

### 6. GPU 帧时异常的归因复核

#### 原始观测与测量边界

整合对照中的完整 GPU 帧 p50 增加约 10.5%。当时关闭了时间戳，`frameUs` 覆盖 CPU 提交、深度读回和队列同步，不是纯 GPU 执行。原始大场景未保存频率和共享负载遥测，不能事后指定唯一根因。

复核先用同一新版二进制连续短测，p50 为 11.693 ms 和 12.980 ms，差异约 11.0%。采集到的显卡频率为 450–1,950 MHz，功耗状态覆盖 P8–P0，且有其他桌面程序共享 GPU。这些是实测干扰因素，不是对原大场景慢帧的直接归因。

原示例只预热五帧，驻留页数连续五帧不创新高也不能证明整条相机轨迹的缓存已收敛。24 帧与 240 帧运行的末帧四边形数不同；相同采样长度下两个版本的计数一致。不同运行长度的绝对值不直接比较。

#### 延长运行与交替对照

后续在同一小场景上每轮采样 240 帧，每个版本、每种计时模式各运行两轮，按平衡顺序交替。

| 测量项 | 改动前 | 改动后 |
| --- | ---: | ---: |
| 关闭时间戳，端到端帧耗时 | 9.931 ms | 9.600 ms |
| 开启时间戳，GPU 队列区间 | 9.295 ms | 9.434 ms |

两行来自不同轮次，不相减推算 CPU 开销。时间戳区间包含队列空档和同步，仍不等于着色器活跃时间。20 次诊断运行共采样 2,208 帧，PNG 配对一致、零缺页；未重跑原始大场景。

**归因结论：未建立稳定的 10.5% 代码回退，也未建立 GPU 提速。** 本轮不改 GPU 渲染代码。后续比较需分开报告端到端帧时和时间戳队列区间，并对重复相机周期、时钟状态与共享负载保留记录。


### 检查记录

| 阶段 | 输出验证 | 当时的检查结果 |
| --- | --- | --- |
| PR CPU 整合 | 92 条记录、46 对 PNG 字节及逻辑计数一致 | 定向测试 325 项通过；改动范围内格式、Clippy 与 GPU release 构建通过 |
| GPU 归因复核 | 20 次运行的 PNG 一致、零缺页 | 未修改渲染代码；不以该复测替代完整场景验收 |

### 本地证据

| 阶段 | 路径 |
| --- | --- |
| 三版本筛选 | `out/pr50-bench-20261228-203609/report.json` |
| CPU 选择性整合 | `out/pr50-cpu-integrate-20261228-210258/report.json`、同目录 `binaries.json` |
| GPU 归因复核 | `out/pr50-gpu-diagnose-20261228-213906/report.json` |

CPU 整合前后 CLI 的 SHA-256 分别为 `51b6042affb092beab4309bdb3dd115b1cc25c6ae9182c8ea7b5e0384ab5f106` 和 `305fefa5ae2cf94f0d4cf39ec268519b3570bae04e5565b03804377a3c99d132`。复查时先匹配阶段、二进制和输入，再核对采样长度、有效预算、内容开关及 PNG；不以当前工作区或另一个 release 替代冻结构建。

## English record

### 5. PR #50: Compare versions before selecting changes

#### Three-version screen

The screen compared remote `main` (`2d3a035`), the PR (`ded3a59`), and local `d152bb4` plus frozen uncommitted sources. All 129 run records succeeded, with zero missing GPU pages and equal effective budgets. The PR's real-scene PNGs differed from the other builds. These were candidate-selection measurements, not equal-image speedup evidence or justification to replace the local GPU implementation wholesale.

#### Scope and behavioral constraints

Integration selected referenced-palette preparation and lookup improvements, plus conservative CPU projection rejection against completed-batch depth. Public state IDs, access to unused models and colors, local wall/model semantics, protocol v5, default full-mesh caching, PNG bytes, and logical pixel counts were preserved.

All 77 GPU source files remained byte-identical. The GPU benchmark prepared RAM geometry before timed frames, and CPU completed-batch rejection did not run in the GPU draw path. Source identity alone does not prove that runtime frame times cannot change.

#### Before and after integration

The baseline was the frozen local build immediately before integration, not remote `main` or an archived R3/R9 measurement. Small cases alternated builds. Each complete CPU/GPU case ran once per build.

| Measurement | Samples per build | Before | After |
| --- | --- | ---: | ---: |
| CPU, cropped scene | Median of 5 runs | 2,216 ms | 1,896 ms |
| CPU, small mixed scene | Median of 5 runs | 386 ms | 405 ms |
| CPU, full scene at 4K | 1 run | 14,191 ms | 13,466 ms |
| Service, default cache, repeat requests | Median of the last 2 requests in each of 3 processes | 455 ms | 333 ms |
| Service, forced streaming, repeat requests | Median of the last 2 requests in each of 3 processes | 1,344 ms | 1,428 ms |
| GPU path, full scene, end-to-end frame time | p50 over one 60-frame run | 15.337 ms | 16.942 ms |

The first five rows are process or request wall time; the last is `frameUs` p50. Repeated forced-streaming requests rebuild geometry and are not cache hits. The CPU crop and cached requests improved; the mixed scene and forced streaming worsened. Some ranges overlapped. The integration did not establish a benefit for every workload.

### 6. Attribution review of the GPU frame-time increase

#### Original observation and timing boundary

The full GPU comparison after integration had about 10.5% higher frame p50. Timestamps were disabled. `frameUs` included CPU submission, depth readback, and queue synchronization, not pure GPU execution. The original large run had no clock or co-tenant telemetry, so a unique cause cannot be assigned retrospectively.

Two consecutive short runs of the same post-change binary produced p50 values of 11.693 ms and 12.980 ms, a difference of about 11.0%. Sampled GPU clocks ranged from 450 to 1,950 MHz and power states from P8 to P0, with other desktop programs sharing the GPU. These establish confounders in the follow-up, not the cause of the original full-scene result.

The example discarded only five warm-up frames. Five frames without a new high in resident pages did not establish camera-cycle cache convergence. The final quad counts differed between 24-frame and 240-frame runs but matched between builds at each duration. Absolute values from different durations are not directly comparable.

#### Longer runs and balanced order

The longer controls used the same small scene, 240 samples per run, and two runs per build in each timing mode, alternating builds in balanced order.

| Measurement | Before | After |
| --- | ---: | ---: |
| End-to-end frame time, timestamps off | 9.931 ms | 9.600 ms |
| GPU queue interval, timestamps on | 9.295 ms | 9.434 ms |

The rows come from different runs. Subtracting them does not give CPU time. Timestamp intervals include queue gaps and synchronization, not just active shader execution. Twenty diagnostic runs sampled 2,208 frames with matching PNG pairs and no missing pages. The original large scene was not rerun.

**Attribution verdict: neither a stable 10.5% code regression nor a GPU speedup was established.** No GPU rendering code changed during this review. Future comparisons must report wall-frame time and timestamp queue intervals separately, retaining evidence of repeated camera cycles, clocks, and shared load.


### Check records

| Stage | Output validation | Recorded checks |
| --- | --- | --- |
| PR CPU integration | 92 records, 46 byte-identical PNG pairs and matching logical counts | 325 focused tests; scoped formatting, Clippy, and GPU release build passed |
| GPU attribution review | Matching PNGs across 20 runs; zero missing pages | No rendering changes; not a replacement for full-scene acceptance |

### Local evidence

| Stage | Path |
| --- | --- |
| Three-version screen | `out/pr50-bench-20261228-203609/report.json` |
| Selected CPU integration | `out/pr50-cpu-integrate-20261228-210258/report.json` and `binaries.json` in the same directory |
| GPU attribution review | `out/pr50-gpu-diagnose-20261228-213906/report.json` |

The CLI SHA-256 values before and after CPU integration are `51b6042affb092beab4309bdb3dd115b1cc25c6ae9182c8ea7b5e0384ab5f106` and `305fefa5ae2cf94f0d4cf39ec268519b3570bae04e5565b03804377a3c99d132`. Match the stage, binary, and input first, then sample count, effective budget, content flags, and PNG. The current workspace or another release is not a substitute for a frozen build.

---
title: "渲染与 PNG 输出"
description: "正交投影、CPU/GPU/DDA 可见性与透明混合、像素预算及 PNG 输出语义。"
---

渲染流程依次投影场景几何、解析可见性与透明混合、下采样内部样本并编码 PNG。CPU、GPU 和实验性 DDA 在精度与混合方法上存在差异；后端选择与投影精度是独立选项。

以下参考配置使用 CPU 和精确投影，将带水池与石阶的建筑渲染为 512 × 512 透明 PNG：

```bash
blockscope render scene.litematic --backend cpu --precision exact --width 512 --height 512 --supersample 2 --output reference.png --json
```

该图像包含 512² 个输出像素，取景、遮挡测试和纹理采样使用 1024 × 1024 内部画布。比较水面颜色或石阶边缘前，须核对标准输出中的 `backendUsed`、`internalWidth`、`internalHeight` 和 `renderReport.renderBounds`，使取景与采样网格一致。默认 `--backend auto` 在 CPU 和 GPU 之间选择；`--precision exact` 本身不强制 CPU 执行。

## 世界坐标与采样投影

相机采用正交投影。偏航 0° 时从南面（+Z）向北看，45° 时从西南看，225° 时从东北看。默认偏航 45°、仰角 30°。顶点的世界坐标是 `MeshPage.origin` 加上页内坐标。

`Camera::new` 优先使用 `RenderOptions.render_bounds`，未提供时才用 `Scene.bounds`。渲染边界可包含伸出方块的模型和补充几何，不改写原场景。例如，只有一格的旗帜即使没有方块实体 NBT，模型也可能高出这一格。流式构网格时，CLI 会先检查可能越界的模型，不必为了取景保留完整网格。

设 `W`、`H` 是输出宽高，`S` 是超采样倍数，`C` 是渲染边界中心。把偏航角 `y` 和仰角 `e` 转成弧度。默认取景将包围盒八个角投影到相机的右轴和上轴，所得宽高记为 `dx`、`dy`。每边留出 `p = 16` 个输出像素：

```text
F = normalize([cos(e) sin(y), -sin(e), -cos(e) cos(y)])
R = normalize(cross(F, [0, 1, 0]))
U = cross(R, F)
k = S × min((W - 2p) / dx, (H - 2p) / dy)
q = world - C
x = W × S / 2 + k × dot(q, R)
y_screen = H × S / 2 - k × dot(q, U)
depth = dot(q, F)
```

PNG 原点位于左上角，屏幕 Y 轴与 `U` 反向。深度越小，表面越近；穿过 `C` 的平面深度为零，负深度仍可见。`--sphere-fit` 用包围球直径代替 `dx` 和 `dy`，保持环绕过程中的比例不变，但静态图可能包含更多留白。库调用方可用 `camera_target` 指定画面中心，并以正数 `camera_zoom` 缩放 `k`。

默认输出 1024 × 1024，`S = 2`，背景透明。`S` 只能取 1–4。宽高各不超过 4096，且须大于两倍边距；角度须有限，仰角在 ±89.9° 内。默认限制分别是 16,777,216 个输出像素和 33,554,432 个内部采样点。比如 4096²、`S = 2` 只超出后一项。分带不能绕过校验；`--force-limits` 放宽像素总数限制，不改变单边上限。详见[资源限制](/zh/user/limits)。

## 表面准备

网格构建器按 16 × 16 × 16 方块分页。工作线程从只读材质快照读取模型，使用页外一格邻域判断遮挡和顶点环境光遮蔽（AO）。结果按页顺序提交，因此共面表面的写入优先级不由线程完成顺序决定。无外部资源时，方块采用内置颜色；纹理和模型来源见[资源包材质](/zh/textures)。

- **水和熔岩。** 源头和下落流体的列高为 `8/9`，等级 1–7 为 `(8 - level) / 9`，上方有同种流体时为 1。同种流体之间不画共享面。顶角由相邻列加权计算，源头高度的权重为 10，较低列为 1。因此池边顶角不一定恰好是 `8/9`。含水的非完整方块保留原模型并叠加水面。渲染使用静态纹理，不模拟流动动画或水覆盖层。
- **红石线。** 内置平面和资源包着色都按 `power=0..15` 取色。内置平面不表达连接方向，连接形状取决于资源包模型。
- **纹理与光照。** UV 以 Q12 存储，`round(uv × 4096)` 后钳制到 `i16`，可表示范围为 `[-8, 8)`。默认 `nearest`，`--texture-filter linear` 使用双线性采样，不使用多级纹理。默认 `simple-ao-v1` 对启用明暗的面取 `shade = 0.55 + 0.45 × max(dot(normal, [1,2,1] / √6), 0)`，否则取 1。顶点 RGB 乘以 `shade` 和四档 AO，再插值并乘纹理颜色；明暗不改变 alpha。`flat-v1` 忽略方向和 AO。没有天空光或方块光传播、投影阴影和泛光。

两项可选网格优化会改变投影输入。`--greedy-mesh` 仅在同一页内合并共面、同向、材质和 UV 一致、AO 均匀且相同的轴对齐单位面，排除半透明面。为避免 UV 溢出，有纹理面每轴最多合并 7 格，无纹理面最多 16 格。`--quantize-mesh` 尝试将非网格顶点舍入到 `1/1440` 方块，而非始终保留原始浮点位置。边缘像素比较须关闭这两项。

## CPU 可见性与透明混合

普通单面四边形满足 `dot(normal, F) >= 0` 时会被剔除。光栅器把投影后的候选面分到相交的屏幕块。默认块边长为 `clamp(ceil(√(W × H × S² / 1024)), 8, 64)` 个内部像素，与线程数无关。示例中块边长为 32。每块独立保存四通道 `f32` 颜色和 `f64` 深度。

1. 三角形边函数沿扫描线缩小候选区间，在 `(i + 0.5, j + 0.5)` 测试覆盖，并用重心坐标插值。`pixelsTested` 统计裁剪区间内参与测试的片元，`pixelsWritten` 统计写入次数。同一位置可能被多次覆盖，两者均不表示最终可见像素数。
2. 不透明面和镂空面先绘制。镂空片元采样 alpha 小于 0.5 时丢弃；通过测试且比已有深度近时写入颜色和深度。普通面深度相等时，保留首次写入。
3. 每个屏幕块按三角形三个顶点的平均深度，对半透明面进行稳定的从远到近排序。示例中的水面片元仅在严格位于石阶前方时混合，不写深度。表面在三角形内部相交时，该顺序只能近似表示遮挡。实体贴花、眼睛等特殊通道具有独立的深度和混合规则。

CPU 和 DDA 对轴对齐面使用相同深度公式。若面位于 `axis = a`，采样射线原点为 `O`，且该轴方向分量不接近零，则 `depth = (a - O[axis]) / F[axis]`。该公式避免共面三角形的独立插值误差导致水面错误穿透石阶。斜面仍使用插值深度。

`exact` 用 `f64` 保存普通不透明和镂空面的投影点，每个投影四边形占 128 字节；`fast` 改用 `f32`，占 80 字节，可能改变边缘覆盖和最近邻采样。半透明三角形另存 `f64` 排序键。`exact` 下，若顶点相对取整后的相机中心能无损还原，就保存局部位置，在分块和重放时用 `f64` 投影；否则与 `fast` 一样保存紧凑的 `f32` 投影点。`exact` 是回归比较的基准，不代表所有中间量都是双精度。

## GPU 后端

源码构建用 `cargo build --release -p blockscope-cli --features gpu`。发布工作流为 Windows、macOS 和 Linux GNU 启用 GPU；Linux musl 和 WebAssembly 使用 CPU。离屏 `wgpu` 后端拒绝软件适配器，不需要创建显示窗口。

`auto` 使用完整网格的四边形数，或流式构建前的确定性分页抽样估值，结合内部像素数、线程数、视角数、流式模式和设备初始化状态比较成本。小网格、无法摊销初始化成本的单视角任务，以及不满足精度或显存条件的场景使用 CPU。策略校准参数和历史测量见[性能评测](/zh/performance)。

- **精度。** 着色器先以相机为原点，再用 `f32` 投影。渲染边界任一轴的跨度，或相机中心到该轴任一端的距离，超过 16,777,216 方块就不适合 GPU。绝对世界坐标很大本身不构成拒绝条件。
- **显存。** 工作集预算为显存总量的 60%，包括内部颜色和深度目标、可选的两个透明度目标、按行对齐的读回缓冲区、上传暂存区和图集。Windows 通过 DXGI 查询专用显存；Linux 取 sysfs 可读显存总量中的最大值，多卡时未必对应所选适配器。查不到时，独显按 2 GiB、其余按 1 GiB 估算。可用正整数 `BLOCKSCOPE_GPU_VRAM_BYTES` 覆盖**总字节数**，之后仍乘 60%。这是预算，不是当前空闲显存。
- **强制选择的例外。** 普通场景显式指定 `--backend gpu` 时，缺少 GPU 支持、硬件适配器或不满足上述条件会报 `BACKEND_UNAVAILABLE`。但 CLI 在创建 GPU 会话前会把含相机朝向模型（billboard）或专用实体纹理通道的完整网格交给 CPU。启用 GPU 的构建能直接绘制静态零相位的末地传送门和网关，不画网关光柱；未启用时，真正提交这类材质的场景也改用 CPU。以 `backendUsed` 为准。

离屏会话把不透明和镂空四边形作为实例上传，每个 `GpuQuad` 占 92 字节，由顶点着色器展开为两个三角形。设备、流水线和材质图集可在进程内复用。着色器在各纹理自身的矩形内环绕采样，双线性过滤不会读到相邻贴图。

半透明三角形按视角分别投影。内存中最多暂存 262,144 条，超过后按深度写入 128 个临时桶，从远到近读回并在批内排序。查看 `gpu.wboitUsed` 可区分两条混合路径：

- 支持加权混合顺序无关透明（WBOIT）时，用两个 `Rgba16Float` 目标累积颜色和剩余透射率。颜色近似为 `Σ(rgb × alpha × weight) / Σ(alpha × weight)`，权重取决于深度；总 alpha 为 `1 - Π(1 - alpha)`。最后叠到不透明图像上。
- 不支持时，按提交顺序用预乘 alpha 混合。大桶可能分多批处理；不要假定所有透明面都经过一次全局排序。

GPU 与 CPU 的一致性以视觉结果为准，不保证逐字节相同。即使 alpha 覆盖相同，量化、边缘规则和透明混合仍可能改变颜色。历史驱动对比未达到差异像素占比 0.1% 的目标；该目标不是当前保证，GPU 输出不能替代 CPU 基准图。

## 实验性 CPU DDA

```bash
blockscope render scene.litematic --backend dda --width 512 --height 512 --supersample 2 --output rays.png --json
```

DDA 对每个内部采样点发出一条平行射线，沿网格分层跳过空区，不构建完整方块投影表。示例的 `rays = 1048576`。DDA 要求单视角 PNG 文件、`--precision exact` 和 `--stream-mesh auto`，拒绝贪心合并、顶点量化、终端输出和 `--no-file`。自动选择与服务协议均不使用 DDA。

每个 16³ 区段有局部调色板和一个 64 位掩码，每一位表示一个 4³ 子区是否被占用。重叠时以后出现的区域为准，空气也能覆盖原方块。越出所在格的面还会登记到可能命中的相邻格；扩大遍历范围本身不改变取景。CLI 另行计算静态模型和补充几何的渲染边界。

射线经过网格面、棱或角时，遍历器检查相邻格。若浮点舍入使擦边射线的入口略晚于出口，只有入口仍在三个闭区间的坐标容差内才访问这一次边界。只有起点已在网格面上且法向分量仅为舍入误差时，才把近似平行当成平行；离开该平面的射线仍可能命中远处方块。

普通表面按每条射线的实际交点排序。四边形共享对角线只计一次，折叠面则可能有两个不同交点。最近的不透明面或通过 alpha 测试的镂空面截断后面的命中。前方半透明层从近到远累积：初始透射率 `T = 1`，每层贡献 `T × alpha × rgb`，再令 `T = T × (1 - alpha)`。剩余透射率用于终止面；没有终止面时用于背景。交点顺序、共享边覆盖和投影精度都可能使 DDA 与 CPU 光栅图不同。

CLI 在创建输出前准备实体、物品和告示牌文字，调用 `DdaRenderer::new_with_supplement`。库里的 `DdaRenderer::new` 只处理方块，遇到保留的实体或方块实体记录会报 `DDA_UNSUPPORTED_CONTENT`。`--ignore-block-entity-nbt` 会丢掉告示牌文字等细节，从截断的 `TileEntities` 恢复时还可能丢掉后续记录。资产要求见[命令行指南](/zh/user/cli)。

DDA 的 JSON 单独报告 `supplementalGeometry`、`sectionsSkipped`、`subcellsSkipped` 和 `cellsVisited`。`indexBytes` 是准备阶段的分配峰值，`peakWorkingBytes` 包括工作线程的受计量内存，`peakPixelBytes` 单列像素缓冲区。它们不能直接相加当作进程峰值。

## 网格、投影表与像素内存

网格保留、投影分批和像素分带是独立决策。`--stream-mesh off` 保留完整网格时，CPU 仍可能分批投影；逐页构建网格时，也可能保留整帧像素。

| 对象 | 何时释放 | 代价和限制 |
| --- | --- | --- |
| 网格页 | CLI 默认 `--stream-mesh auto`，`on` 或只写 `--stream-mesh` 也请求流式构建。每批最多 32 页，普通 CPU 流式路径将小批次攒到约 150,000 个四边形再提交，最后一批例外。 | `off` 保留完整网格。需要实体、告示牌文字等补充几何时，即使请求 `on`，CLI 也保留完整网格。 |
| CPU 投影表 | 若 `四边形数 × 每项字节数` 大于 `24 × W × H × S²`，完整网格也分批投影。画完每批就可释放普通不透明和镂空投影记录。 | 颜色和深度跨批保留。半透明面须等遮挡确定后再混合。默认超过 262,144 个三角形时，流式路径按 4 × 4 个屏幕块分桶，把 76 字节的记录写到临时文件，重放时保持块内顺序。 |
| CPU 像素 | `--backend cpu --band-rows B` 每次只处理 `B` 行**输出**像素，逐带写 PNG。DDA 默认取 `min(64, H)` 行。 | `B` 在 1 到 `H` 之间。手动分带只接受 CPU 或 DDA 的单视角 PNG 文件，不接受 `auto`、GPU、终端输出或 `--no-file`。 |

CPU 分带时，相机和屏幕块网格只计算一次。光栅器把不透明和镂空面登记到覆盖的各带，必要时写入临时文件；半透明面仍按整图的块顺序处理。每带只重放相交的行，保留完整的超采样组。缩小 `B` 能降低像素峰值，也可能多次读取跨带几何。设置 `BLOCKSCOPE_STREAM_TIMING=1` 可在标准错误查看 `pixel_bytes`、`spool_bytes`、`replayed_quads` 和 `translucent_spilled`。

### 按像素预算自动计算带高

```bash
blockscope render scene.litematic --backend auto --auto-policy cost --pixel-budget-mib 1 --width 512 --height 512 --supersample 2 --output bounded.png --json
```

默认策略为 `existing`。`cost` 要求 `--backend auto`、单视角 PNG 文件和自动带高。`--pixel-budget-mib` 仅适用于 `cost`，值为正整数。整帧 CPU 像素缓冲区按以下字节数与预算比较：

```text
fullPixelBytes = 28 × W × H × S²
rowBytes       = W × (28 × S² + 4)
bandRows       = min(H, floor(pixelBudgetBytes / rowBytes))
```

每个内部采样点预留 16 字节颜色、8 字节深度和 4 字节 RGBA8。分带另为每个输出像素预留 4 字节。仅当 `fullPixelBytes` **超过**预算时，CLI 计算带高并选择 CPU 分带；预算不足以容纳一行时返回 `OUTPUT_TOO_LARGE`。未指定预算或预算可容纳整帧时，仍执行通常的 CPU/GPU 选择。预算不含网格、纹理、分块列表、压缩、临时磁盘和显存。

示例整帧需预留 28 MiB，每行 59,392 字节，1 MiB 可放 17 行。成功后，标准输出的 `backendUsed` 是 `cpu`；标准错误另有一行以 `auto-decision ` 开头的 JSON。其 `schemaVersion` 为 2，`executed` 和顶层 `recommendation` 都是 `cpu-banded`，`bandRows` 为 17。`mesh` 表示网格是 `full` 还是 `streamed`，与是否分带无关。

**`dda.reference` 只是历史对比，不参与调度。** 只有场景和选项接近历史薄层样本时，`dda.reason` 才为 `reference-only`，并附上该样本模型的 CPU、DDA 时间估计。即便 `dda.reference.recommendation` 是 `dda`，也不会执行 DDA。其余情况下 `reference` 为 `null`，原因见 `dda.reason`。模型适用范围见[性能评测](/zh/performance)。

## 样本混合与 PNG 编码

对于普通源覆盖混合，设源和目标的非预乘颜色分别为 `Cs`、`Cd`，alpha 分别为 `As`、`Ad`。结果为 `A = As + Ad × (1 - As)`，预乘颜色为 `A × C = As × Cs + Ad × (1 - As) × Cd`。

CPU 和 DDA 先将内部采样结果量化为非预乘 RGBA8，再对每组 `S × S` 个样本做盒式过滤。输出 alpha 为 `ΣA / S²`，RGB 为 `Σ(A × C) / ΣA`；若 `ΣA = 0` 则输出全零。GPU 从预乘 RGBA8 目标读回，先求和再除以 alpha。比如四个样本中只有一个是不透明红色，其余全透明，结果应为 `(255, 0, 0, 64)`，而不是暗红色。这里没有完整的线性色彩管理。

CPU 分带和 DDA 共用逐行写入器。所有带沿用同一份自适应过滤历史和一个 zlib 流，在目标同目录的临时文件中回填 IDAT 长度，写完才替换目标。失败时已有文件不变。普通整帧 CLI 路径直接创建目标文件，不提供同样的替换保证。

## 多视角与帧序列

`--views 45,225 --output pool.png` 代替单一偏航角，按请求顺序写出 `pool-45.png` 和 `pool-225.png`，不拼图。最多 64 个有限角度；按解析后的数值拒绝重复角度。单视角 `--json` 返回对象，多视角返回数组，每项包含 `output`、`statistics` 和 `renderReport`，实际后端在 `statistics.backendUsed`。

- CPU 流式构网格时逐个视角重建。保留完整网格时可分批并行，批内平分线程，输出 RGBA 缓冲区每批预算为 256 MiB，不包括内部画布。`--threads 0` 使用可用并行度，显式线程数最多 256。
- GPU 只对单视角流式构网格。多视角保留完整网格，同批共用不透明和镂空实例上传，各自投影半透明面。批量大小还受显存预算限制。
- 服务协议 v5 的 `streamMesh` 默认 `off`。启用流式时只支持单视角，遇补充几何返回 `STREAM_MESH_UNSUPPORTED`，不会像 CLI 那样自动保留完整网格。见[服务模式](/zh/user/service)。
- 视频另用 `GpuFrameSession` 复用常驻几何。若创建会话失败，`auto` 可以改用 CPU。外部 ffmpeg 的编码选择独立于光栅后端；MP4 的 `--encoder auto` 按输出尺寸探测硬件，失败后用 `libx264`，显式选择硬件则不静默回退。GIF 使用软件编码和两遍调色板处理。

## 图像差异诊断

1. **CPU 分带与调度。** 同一构建、输入、资源和渲染选项下，`reference.png` 与 `bounded.png` 的字节应相同。仅改变 CPU 线程数、网格流式开关或手动带高，也应保持一致。回归用例见 `crates/cli/tests/auto_cost.rs`、`band_output.rs` 和 `crates/render/tests/render.rs`。
2. **几何与取景。** 整体平移或比例变化应核对 `renderReport.renderBounds` 和补充几何，对应用例见 `crates/cli/tests/base_bounds.rs`。侧视覆盖定位用例位于 `crates/render/src/dda/tests/parity.rs`：3 × 2 × 1 石块，65 × 64、`S = 1`、偏航 90°、仰角 0°。按零基坐标，像素 `(40,16)` 应被覆盖，`(41,16)` 应透明。
3. **后端差异。** 同一 DDA 构建改变线程数和带高应保持 PNG 字节一致，对应用例见 `crates/render/src/dda/tests/render.rs`。跨后端比较须解码 PNG，分别计算覆盖范围、差异像素比例和最大通道差。`crates/render/tests/gpu.rs` 中的 GPU 用例可能因无适配器而跳过。`fixtures/golden/render/` 中的小型合成基准图不能替代真实场景验证。

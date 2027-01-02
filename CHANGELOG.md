# 变更日志

[English](CHANGELOG.en.md)

本文件记录面向用户的变更。格式参考 [Keep a Changelog](https://keepachangelog.com/zh-CN/1.1.0/)，
版本号遵循 [Semantic Versioning](https://semver.org/lang/zh-CN/)。

## [Unreleased]

### 破坏性变更

- 移除实验性 CPU 射线出图后端。请使用默认 CPU 出图，或用 `--backend cpu` 明确指定。Rust API 删除 `blockscope_render::dda` 模块及其 `DdaRenderer`、`DdaLimits`、`DdaStats`、`DdaError` 和 `check_scene`。`--auto-policy cost` 的 `auto-decision` 诊断升级为 schema 3，删除 `model` 和 `dda` 字段。
- `blockscope render house.litematic` 改为 `blockscope house.litematic`。默认在当前目录生成 `house.png`，重名时依次使用 `house-2.png`、`house-3.png`。多视角共用编号，如 `house-2-yaw-45.png`。结果摘要和 `--json` 的 `output` 显示实际路径。要保留旧文件名和覆盖行为，请加 `-o render.png`。
- 直接出图默认自动选择已安装的客户端 jar，可能改变贴图。版本不符时，警告会显示游戏版本号。用 `--jar`（`--client-jar`）指定文件或目录，或用 `--assets` 指定资源。服务协议不受此项影响。
- 默认显示每张图片的尺寸和大小，以及投影统计、材质、耗时和可用的进程峰值内存。缺失资源会提示。`-q`（`--quiet`）只列保存路径，`--verbose` 显示细节，`--json` 字段保留。

### 变更

- 新增 `--size`，支持 `1080p`、`1440p`、`4k`、`8k`（7680×4320）、`16k`（15360×8640）、`32k`（30720×17280）、单个边长或 `宽x高`。默认仍为 1024×1024。
- 本地 CPU 静态 PNG 支持每边 33–32768 像素、1–4 倍超采样。默认分批写出大图。两个投影以 32K、2 倍超采样在 Ryzen 9 9900X 上耗时约 0.71–2.63 秒，峰值内存 94–113 MiB，每张 PNG 为 18–307 MB。部分看图软件无法打开这么大的图片。单边超过 4096 且超过整帧采样上限时，`--stream-mesh off` 的单视角 CPU PNG 自动分带。服务、监督进程、Worker、动画和库的默认上限不变。
- 每种尺寸各测一次。S1 Heavy 绘制时间在 1024 下减少 1.6 毫秒，在 4K 下增加 0.2 毫秒。小房子两种尺寸均减少 0.1 毫秒。四张 PNG 均与主线逐字节一致。

- `blockscope FILE`、`bench` 和 `serve` 的原生 CPU 全帧流式静图默认从前向后走访，多个视角共享占用遮罩。跳过的隐藏几何不计入面数额度、三角形和像素工作量。`meshMs` 包含一次性准备，每个视角的索引构建、绘制和统计计入 `renderMs`。
- `bench` 该路径的 `blocksVisited` 和 `blocksRendered` 均统计覆盖后的非空气格，`unknownBlocks` 统计其中的未知方块。旧版受候选页和遮挡预筛影响。`pages` 从统计产生几何的方块页改为统计采样命中的方块页，另加补充页。
- Worker 仍分批处理方块和补充几何。CLI 和服务的 `off` 仍保留完整网格。
- 服务协议升级到 v6：PNG 每个视角的 `streamMesh` 默认为 `auto`。仅支持 v5 的客户端需要升级；若需保留旧版默认行为，应发送 `"streamMesh": "off"`。

### 修复

- 使用旧版贴图的悬挂式告示牌现在从正反两面都能看到锁链。链环间的空隙会露出后方的方块，不再让整张图出现透明的破洞。
- 面向镜头的方块、物品和文字展示现在以实体位置为中心整体旋转。与 Minecraft 一致，垂直模式保留存档中的俯仰角，水平模式保留偏航角。修复了铁轨等表面消失和玻璃上出现多余细线的问题。展示内容的轮廓、位置和明暗可能随之改变。
- 方块实体缺少有效坐标时，出图会跳过该项并提示跳过的总数。受影响的告示牌不显示文字。
- `--force-limits` 设置的页数上限现在也用于双箱邻居查询。本地出图遇到文件大小限制时，错误会保留原始代码，并提示何时可对可信文件提高上限。
- 渲染超出支持范围的投影时使用最近版本的实体配置，按资源包匹配改名的实体纹理和方块，并识别旧版炼药锅水位。正式支持范围仍为 1.20–26.3。
- 墙柱和四面墙身都关闭时，不再绘制多余的墙柱或误报模型缺失。修正砖和瓦类墙、楼梯及台阶的备用贴图名称。
- 渲染时按区域的数据版本补全原版方块缺少的属性，修复石英柱和深板岩顶面误用侧面纹理的问题。已有属性值保持不变。
- 修复 CPU 渲染在半透明面共边和四边形对角线上重复混合的问题。采样点恰好落在边上时，对应的 PNG 像素可能改变。

## [0.6.1] - 2026-12-29

### 修复

- 修复黄金 manifest 回归用例绑定旧发布版本、导致升级版本后发布门禁失败的问题。
  测试使用固定的版本输入，CLI 则单独验证输出的解析器版本与当前包版本一致，
  其余黄金字段和完整 JSON 比较保持不变。
- 本版继承 [0.6.0](https://github.com/Linvin-1233/Blockscope/releases/tag/v0.6.0)
  的实体支持、实验性 DDA、自动 CPU/GPU 选择和 3D GPU 库会话；不改变渲染行为。
  保留已公开的 `v0.6.0` 标签，不改写该版本历史。

[Full Changelog](https://github.com/Linvin-1233/Blockscope/compare/v0.6.0...v0.6.1)

## [0.6.0] - 2026-12-29

### 新增

- 实体渲染：读取 `.litematic` 保存的实体位置、朝向和 NBT，按版本解析模型、
  材质、变体与静态姿态；支持已登记的生物、盔甲架、掉落物、展示框、画作、
  载具和展示实体，以及物品、方块和文本附件。`render`、`mesh`、`animate`、
  `bench` 与 `serve` 接入实体几何，`inspect`、`stats` 与 manifest 报告实体数量。
- 方块实体与文本：保留方块实体 NBT，绘制告示牌文字等已支持细节；支持正反面
  文字、染色、发光描边与 `text_display`。文本层支持 JSON 组件、legacy `§`
  格式码、字体资源、换行和对齐。`--no-entities` 与 `--no-block-entity-details`
  可分别关闭普通实体和方块实体细节，`renderReport` 提供内容、资源与诊断报告。
- 物品模型：兼容旧版 `tag` 与新版 `components` 物品栈，解析旧版模型 overrides
  和 1.21.4+ 模型树，提供 generated/cuboid 几何、显示变换、染色与已支持的
  special 模型，供掉落物、装备附件和展示实体共用。
- 实验性 CPU DDA 后端：显式使用 `--backend dda`，以分层射线遍历跳过空区域，
  为单视角 PNG 提供另一条可见性与透明合成路径。
- CPU 分带 PNG：`--backend cpu --band-rows N` 逐带写出图像，降低像素缓冲
  内存；分带不消除场景、几何和材质的内存开销，也不绕过输出尺寸限制。
- 交互式 3D GPU 库会话：`blockscope-render` 的 `gpu` feature 提供
  `GpuFrameSession::new_interactive`、紧凑 WBOIT 与 `PageResidencySession`。
  紧凑几何、视锥/面组剔除、共享常驻 arena 和分页缓存供相机连续更新复用。
- 页面常驻会话支持 GPU surface 呈现，在 GPU 上缩小超采样图像并合成窗口背景；
  图片捕获仍需显式回读。另提供有界、可取消的后台 RAM 几何准备、可选 GPU
  时间戳和 `residency_profile` 诊断例程。
- 实体、物品和模型的覆盖率、版本审计及视觉报告工具，供维护者使用本地资源
  检查缺口；候选数据和自动报告不会自动取得人工视觉批准。

### 变更

- 增强既有的自动 CPU/GPU 选择，而非首次引入自动后端：结合网格规模、内部
  像素数、线程、视角数、流式模式、设备初始化状态、精度与显存预算评估路径。
  `auto` 默认仍只选择 CPU/GPU；固定成本模型不保证在每台机器上选中最快后端。
- `render --auto-policy cost --pixel-budget-mib N` 可在整帧 CPU 像素缓冲超过
  预算时改用 CPU 分带。`auto-decision` 诊断升级为 schema 2；`dda.reference`
  仅保留历史参考机比较，不根据 CPU 型号推荐，也绝不调度 DDA。
- CPU 流式网格/渲染复用同线程预算的 worker，提前剔除普通背面并复用相机原点；
  GPU 常驻与上传路径减少重复命令和中间复制。性能记录仅适用于所列输入、
  构建和硬件，不构成跨机器加速或帧率保证。

### 修复

- 修复实体/物品 UV、合并贴图集偏移、显示变换、保存装备与部分静态姿态选择，
  以及分页交互预览缺失玻璃、水和冰等半透明几何的问题。
- 修复 CPU/DDA 轴对齐共面表面的遮挡与 DDA 擦边漏画；修复旧告示牌缺少首行
  字段时丢失后续文字，以及越界基础模型迫使大场景保留完整网格的问题。
- 修复 supervisor 握手、worker 回收与关停时结果丢失/重复；限制 ffmpeg 等待，
  隔离多视角任务的 panic，并拒绝会覆盖同一输出文件的重复视角。
- 兼容 SlopeCraft 5.x 的全零 `BlockStates` 尾部填充并报告警告；默认解压后
  NBT 上限提高到 512 MiB，`--force-limits` 同时提高实体网格和 NBT tag 上限。

### 兼容性与限制

- **服务协议 v4 → v5：** 客户端须检查 `hello.protocolVersion`。v5 默认启用
  实体和方块实体细节，支持请求级 `includeEntities` / `includeBlockEntityDetails`
  及 `renderReport`，缓存区分内容开关。需要补充几何的服务请求不能网格流式
  渲染，请使用 `streamMesh: "off"`；CLI 则保留完整网格。
- **Rust API 破坏性变更（0.x）：** `MeshPage` 新增 `instances`，`Mesh` 新增
  `states` / `state_names`，`MeshBuildOptions` 新增 `structured`，
  `RenderStatistics` 扩展统计字段；显式结构体字面量需适配。
  `MeshBuildOptions` 可用 `..Default::default()` 保留默认行为；
  `structured` 不能与 greedy 合并同时开启。新增统计字段使用 serde 默认值，
  不代表 Rust 结构体字面量源代码兼容。
- Minecraft 模型、贴图和字体**不随发布包提供**，需自行提供合法的客户端 jar
  或资源包。缺失资源可能回退、跳过内容或产生诊断；成功输出不代表资源齐全。
- 渲染保存的静态状态，不运行游戏模拟或重建瞬时动画；玩家不在实体支持范围。
  26.2 的非玩家 ID 清单覆盖和 1.20.1 基础几何审计不等于全部版本、变体、
  动画、shader、方块实体或最终视觉验收完成。
- DDA 仍为实验性，要求单视角 PNG、`--precision exact --stream-mesh auto`；
  不支持终端、`--no-file`、greedy 或 quantize，也不参与 `auto` 或服务协议。
  需要替换基础方块几何的场景返回 `DDA_REPLACEMENT_UNSUPPORTED`，须改用 CPU
  光栅渲染；DDA 与 CPU 光栅化的命中、边缘和透明排序可能不同。
- 交互式 3D 仅提供 GPU 库会话和开发诊断例程；独立 GUI 仍为本地未发布工具，
  本版不提供通用桌面客户端或 `blockscope view` 命令。紧凑交互会话不支持的
  billboard 内容会明确拒绝，而非静默绘错。
- GPU 与 CPU 输出不保证逐字节相同。需要字节比较时，固定构建、输入、资源和
  参数并显式使用 `--backend cpu --precision exact`。

[Full Changelog](https://github.com/Linvin-1233/Blockscope/compare/v0.5.2...v0.6.0)

## [0.5.2] - 2026-11-10

### 变更

- 将库 crate 统一重命名为 `blockscope-*` 命名空间。

## [0.5.1] - 2026-11-09

### 变更

- 将项目添加到 crates.io。

## [0.5.0] - 2026-11-07

### 新增

- GPU 渲染性能路径：紧凑 `GpuQuad` 实例与着色器内相机变换/UV 解码、按页流式
  上传、进程级纹理图集缓存，以及基于粗粒度深度桶和 WBOIT 的有界内存半透明
  合成。单视角 GPU 分页渲染和共享上传的多视角会话均可用。
- `render`、`bench` 和 `serve` 默认使用 `--backend auto`。策略根据硬件适配器、
  CPU 线程数、网格规模、分辨率、流式模式和 60% 显存预算预测收益；小场景和
  不确定场景留在 CPU，`cpu` 仍是逐字节精确的显式覆盖。
- `serve` 请求新增可选的 `streamMesh`（`off`/`on`/`auto`），支持单视角 GPU
  分页渲染；`statistics.backendUsed` 报告实际后端。
- Windows、macOS 和 Linux GNU 发布包启用 GPU 特性；Linux musl 与 wasm 保持
  CPU-only。Docker 镜像可用 `--build-arg GPU=1` 编译 GPU 支持。
- `render`/`bench` 新增 `--sphere-fit`：按旋转不变的包围球取景，转台和多视角
  动画不会随 yaw 变化忽远忽近。
- 新增库级 `GpuFrameSession` 帧循环：不透明/镂空几何只上传一次，后续帧仅更新
  相机 uniform 并重新投影半透明层，为视频导出复用 GPU 资源。
- 新增 `animate` 命令和 `litematic-video` crate：关键帧相机时间线、MP4/GIF
  ffmpeg 编码、GPU 常驻帧会话与 CPU 逐帧回退。
- `serve`/`supervise` 协议升级到 v4，支持 MP4/GIF 视频任务：`hello.video`
  能力、`animation`/`encoder`/`quality` 请求字段、`kind: "video"` 结果、
  `encodeMs` 以及 `--ffmpeg`。`supervise` 新增 `--video-timeout`（默认 600 秒），
  视频任务不再受 60 秒图片超时限制。
- `--encoder auto` 现在会在目标输出尺寸上探测 NVENC、Quick Sync、AMF、
  VideoToolbox 和 VAAPI，并按平台优先级选择可用硬件编码器；探测失败回退
  libx264。显式硬件编码器不可用时返回 `ENCODER_UNAVAILABLE`，不会静默回退。
- ffmpeg 版本解析支持 `YYYY-MM-DD-git-...` 形式的 nightly 构建。

### 性能

- GPU 视频帧会话复用 readback buffer 并直接从映射内存 resolve，避免每帧
  16 MiB 的额外拷贝。600 帧 1024x1024 ss2 基准的进程峰值 RSS 从 260.2 MiB
  降到 179.8 MiB，总时间从 11.15 s 降到 9.69 s。
- GPU 视频帧会话在初始化时抽取半透明 quad，帧循环不再逐帧扫描全部网格页。
  交错 A/B 中 `projectUs` 中位数从 4.21 s 降到 3.12 s，总时间从 11.51 s
  降到 10.61 s。
- NVENC 质量映射按 libx264 校准为 CQ 32/28/23。medium 的 600 帧输出从
  21.2 MB 降到 13.3 MB，静态帧 SSIM 0.959，与 libx264 medium 的 0.957
  相当。
- 网格构建按解析后的 palette 条目缓存每个模型 quad 的 Q12 纹理坐标，不再为
  每个输出方块重复编码 UV。`000002` client-jar 全量网格基准在 16 轮交替测试中
  mesh 中位数下降 9.3%，PNG 输出逐字节一致。
- CPU 流式渲染把半透明 spill 写入移到后台线程，并在排序当前 bucket 时预读
  下一个 bucket。`000001` client-jar 的受控 A/B 中 render 时间下降约 5%，
  峰值内存不变，PNG SHA-256 与之前一致。离屏 quad/triangle 不再进入 tile
  分箱，tile 内重复的包围盒检查已移除。
- CPU 流式渲染把小网格块累积到 15 万 quad 后再提交，`render` 与 CPU `serve`
  路径都使用该批处理；投影与分箱合并到同一遍页面处理，tile 分箱内存跨 chunk
  复用并限制保留容量。页面容量提示改为跨 chunk 保留，`000001` client-jar 的
  mesh 中位数从 5.5 s 降到 3.0 s。`000002` color 的流式 render 从
  0.67-0.76 s 降到 0.18-0.19 s，`000002` client-jar 从 2.17-2.25 s 降到
  1.85-1.93 s；`000001` client-jar 总时间从 16.6-16.8 s 降到 13.6-14.2 s。
  半透明 spill 每条三角形只编码一次，tile 排序改用带原始顺序 tie-break 的
  不稳定排序。三条基准的 PNG SHA-256 均与改动前一致，峰值工作集约上升
  8-13%。
- CPU 最近邻纹理采样对 `0..1` 范围内的 UV 增加快速路径，跳过重复的
  `repeat` 和取模。`000001` client-jar 的 tile 阶段约下降 4%，render 中位数
  约下降 2.7%；`000002` 在噪声范围内，PNG 哈希不变。
- `render`/`bench` 新增 `--precision exact|fast`。默认 `exact` 路径不变；
  `fast` 用 f32 存储 CPU 投影表，`QuadRender` 从 128 B 降到 80 B，真实 jar
  上 render 提升约 5-16%，代价是少量像素差异。GPU 后端忽略该设置。
- mesh `Quad` 改为页内定点位置 + 轴对齐法线，流体/旋转几何使用页级 f32 侧表；
  真实 jar 的 mesh 内存下降约 10-25%，输出逐字节一致，mesh 构建多约 20-25%
  的 CPU。`Quad.vertices`/`Quad.normal` 已移除，改用 `MeshPage::quad_positions`、
  `MeshPage::quad_normal` 和 `Quad::uvs`。
- `--quantize-mesh` 把流体/植物位置量化到 1/1440 方块单位，不再保留 float
  侧表。流体密集的 `000001` mesh 从 11.3 GB 降到 9.6 GB，流式渲染峰值从
  566.6 MB 降到 543.8 MB，代价是 2.14% 像素变化；`000002` PNG 哈希不变且收益
  很小。该选项默认关闭，精确模式仍是参考。

### 变更

- `litematic-mesh` 的 `Quad` 公开字段变更：`vertices` 和 `normal` 移除，位置和
  法线通过 `MeshPage` 侧表与访问器读取；依赖旧字段的嵌入方需要迁移。
- 仓库自动化改用 Rust 的 `xtask` crate（`cargo xtask <命令>`），
  移除按平台重复的 PowerShell/Bash 脚本，CI 不再安装 Node。
- 完全移除 LOD。`render`、`mesh` 和 `bench` 不再接受 `--lod`，
  `serve`/`supervise` 请求不再包含 `lod` 字段。数据层聚合会丢弃
  block entities、entities 和 pending ticks，无法保留红石等方块级机制，因此
  删除 scene LOD 模块、警告和文档。大结构请改用 `--stream-mesh`、
  `--greedy-mesh` 和分辨率控制。
- `render --stream-mesh=auto` 现在等价于 `on`，始终按页流式构建网格。
- `auto` 可能返回近似 GPU 输出；需要逐字节一致结果时显式使用 `cpu`。
  GPU 与 CPU 在 96x96 参考场景上的最大通道差为 1，但差异像素比例仍高于
  spec 的 0.1% 目标，已在 `docs/performance.md` 记录为未达成。
- `serve`/`supervise` 协议不再包含 LOD 字段：请求和结果中移除 `lod` 与
  `lodMs`，supervisor 的 hello 移除 `defaultLod`，缓存仅按 `inputHash` 命中。
  协议版本为 4（见上文视频任务）。

## [0.4.1] - 2026-10-29

### 新增

- 新增可选的离屏 GPU 光栅化后端（`wgpu`，Metal/Vulkan/D3D12）：以
  `--features gpu` 构建后可用 `--backend cpu|gpu|auto` 选择，服务协议新增
  `backend` 字段和 `hello.backends`，统计结果报告实际使用的后端。GPU 后端复用
  进程级 device/pipeline，支持纹理图集、剪裁、半透明和超采样；默认仍为 CPU，
  逐字节一致的 golden 和确定性保证不变。
- `bench` 和合成 `tile_bench` 示例支持 `--backend gpu`，用于对比 CPU 与 GPU
  的栅格化耗时。
- 新增 Cloudflare Workers 适配器（`blockscope-worker`），支持可配置 HTTP 端点和
  CORS，直接从 `.litematic` 请求体渲染 PNG，并可从 Workers 静态资源加载资源包。
  请求先校验并解析，再读取资源包；请求体按 8 MiB 上限流式读取；解析后的材质集
  按 isolate 缓存。Windows 使用 `scripts/build-worker.ps1` 构建，CI 会检查 wasm
  目标。

### 变更

- `--lod` 不再接受 `auto`，LOD 因子必须显式指定为 `1..=16`；`render`、`mesh`、
  `bench` 和 `serve` 都只接受固定数字。数据层聚合无法保留红石等方块级机制，按
  内存预算自动降级会静默改变输出，因此移除自动选择。启用 LOD（因子大于 1）时
  会向 stderr 打印警告：`Enabling LOD will result in a significant loss of detail`。
- `render` 的 `--stream-mesh` 默认仍为 `auto`；移除自动 LOD 后 `auto` 与 `on`
  等价，始终按页流式构建网格，`off` 保留完整 mesh。
- `serve`/`supervise` 协议版本提升到 2：`lod` 只接受 `1..=16` 的整数，不再接受
  `"auto"`。

### 修复

- 回退配色现在会沿材质变体继承基础颜色：石英柱、楼梯、台阶按石英渲染，不再落入
  品红“未知方块”占位色；屏障等不可见方块不再被绘制。
- 终端图像输出（`--terminal`）现在会先适配可见网格，而不是按原始像素尺寸发送；
  摘要在图像之前输出，后续文字不会把图像顶出屏幕。在 `tmux`/`screen` 内自动检测
  退化为半块字符；stdout 不是终端时给出警告；iTerm2 编码器不再发送凭空的
  `width=auto` / `height=auto` 键。

## [0.4.0] - 2026-10-28

### Added

- CLI 增加统一的终端样式层：`--color auto|always|never`、`NO_COLOR` 支持、完整
  的选项列表、彩色错误/警告和更整齐的人类可读输出；无参数运行 `blockscope` 会显示
  带文字字标的欢迎屏并以 `0` 退出。
- `render`、`bench`、`mesh`、`materials` 在交互终端显示 stderr 进度：网格页数和
  单视角栅格化 tile 百分比；多视角显示视角计数。管道、`--json`、`CI` 或
  `--color never` 时自动关闭，进度不会进入 stdout。
- 欢迎屏字标会按启动时的终端宽度和高度降级，窄窗口和分屏下不会横向溢出；帮助
  文本也会按终端宽度换行。
- 长任务进度条在窗口缩放后自动重排，不会因为折行破坏终端输出。

### Fixed

- NBT 列表、int 数组和 long 数组在分配内存前会先检查剩余输入；截断的小文件
  不能再通过声明超大长度强制分配数百 MiB。
- 资源包目录和 zip 的资产读取在读取/解压过程中就受大小上限约束，避免 zip bomb
  或超大本地文件在检查前被完整读入内存。
- `Scene::new` 会拒绝尺寸与 packed 状态数量不一致或 palette 为空的 region，
  避免错误构造的场景在网格构建阶段 panic；`heap_bytes` 现在计入 block entity
  NBT，serve 的缓存预算不再低估容器数据。palette 只包含空气的 region 会产出
  `EMPTY_REGION` 信息诊断。
- `supervise` 的输入 channel 改为有界，协议单行限制为 1 MiB；队列满时提供真正
  的背压，超长行返回 `INVALID_REQUEST` 而不是无限占用内存。
- `supervise` 未显式指定 `--cache-bytes` 时按每个 worker 的内存上限派生缓存预算，
  不再让每个 worker 使用半台机器的可用内存。
- `supervise` 的输入哈希移到独立线程；队列已满时先返回 `BUSY`，不再先读取文件。
  调用方提供 `input.hash` 时直接用于路由，跳过重复哈希。
- 流式渲染不再使用可能因 worker panic 而永久等待的 barrier，投影完成后按普通
  线程 join 传播错误。
- 资源包 blockstate 的 `x`/`y` 旋转在取负前归一化，`i32::MIN` 不再在 debug
  构建中触发溢出 panic。
- 水流和岩浆不再按单个方块渲染成阶梯状盒子。网格构建读取四周流体列和上方方块，
  用原版权重计算顶面四角高度，隐藏同种流体之间的内部面，并在上方仍有同种流体时
  补成整格；流动水面现在是连续斜坡，也不再出现半透明内面的接缝。
- 含水的不完整方块现在会保留自身模型并补上与周围一致的含水层，包括楼梯、台阶、
  墙、树叶、告示牌、珊瑚，以及始终含水的海带/海草。含水的完整不透明方块会跳过
  含水层；气泡柱直接使用流体表面。
- 红石粉在内置色块材质下不再回退成品红色整方块：新增 1/64 高的扁平粉面模型，并按
  `power=0..15` 使用与贴图路径相同的暗红到亮红渐变。渐变改为平方根曲线，power 0
  和 1 在细粉线上也能明显区分。资源包路径的颜色行为同步。
- 重新生成水方块黄金 PNG，并新增流体表面、同流体剔除、含水方块、红石亮度与多构建
  路径一致性测试。

### Changed

- `serve` 和 `render --views` 最多接受 64 个视角；多视角按输出字节预算分批渲染，
  每个视角渲染后立即写出并释放 RGBA 缓冲，内存不再随视角数量线性增长。
- `serve` 在解析输入和建网格之前校验尺寸、视角、光照、背景、纹理过滤和输出目录，
  非法请求不会先消耗一次完整解析/网格构建。
- `input.hash` 在协议文档中明确为调用方声明的缓存身份：命中缓存时信任该值，
  未命中时才重新读取并校验。
- `render` 的 `--stream-mesh` 默认改为 `auto`：固定 LOD 时自动按页流式渲染，
  `--lod auto` 仍保留完整 mesh 以选择因子；`--stream-mesh=off` 可恢复完整 mesh，
  `--stream-mesh` / `on` 强制流式。默认路径避免了大场景全量 mesh 的峰值。
- 半透明 `Triangle` 的投影点改为 f32，并去掉恒为 translucent 的 layer 字段；
  深度排序键仍为 f64，结构从 112 B 降到 72 B。带客户端材质、`000001`、
  `--stream-mesh` 的峰值从 2.28 GB 降到 1.52 GB；黄金 PNG 测试保持不变。
- 流式渲染在半透明三角形超过 262,144 个时，把精确记录溢写到临时 bucket
  文件，并按 bucket 逐个排序渲染。`000001` + client jar 的峰值从 1.52 GB
  降到 **618 MB**，PNG SHA-256 不变；临时目录在渲染结束时删除。新增
  `TEMP_STORAGE_FAILED` 错误码。

### Performance

- 箱子状态先走方块实体模型，不再先解析随后会被丢弃的资源包 blockstate 模型。
- 材质快照不再为每个状态构建最终会被资源包模型替换的回退几何。`ColorBlockCatalog`
  新增只解析颜色/图层/可用性的 `resolve_style`，资源包模型和箱子只取样式；回退模型
  仅在真正需要时构建。`ModelChain` 缓存改为共享 `Arc`，纹理透明度在解码时计算并缓存。
  `000001` + 26.2 client jar、23,813 个状态、512x512/超采样 1 下，材质快照从
  2.6-2.7 s 降到约 0.6 s，`materials` 从 3.1 s 降到 1.3 s，总渲染从 18.6 s
  降到 14.8 s；统计和黄金 PNG 不变。
- 含水层会为每个可见的含水方块增加半透明面。`000001` 这类包含约 320 万个
  `waterlogged=true` 状态的随机压力场景，512x512/超采样 1 的 render 从约
  3.1 s 增至 5.2 s；普通建筑（如实测的整流器细节场景）总耗时基本不变。

## [0.3.0] - 2026-10-27

### Added

- 新增 `--greedy-mesh`：在页内合并同法线、同平面、同材质、同光照且 AO 均匀的
  共面单位面，减少平坦结构的 quad 数和 mesh 内存。默认关闭，因为随机调色板场景
  收益很低而合并本身有成本；大平面、墙体和重复结构的收益明显。

### Changed

- `render`、`bench`、`serve` 和库调用现在拒绝单边超过 4096 像素的输出请求，与协议
  文档一致；总像素预算不变。此前只检查总像素数，极端长宽比可能绕过协议约定。
- 网格构建按 16x16x16 页缓存方块及其边界，并把每个 region 的 palette 预解析为
  不可变材质表，剔除和环境光遮蔽改为数组索引；缓存每个格子的遮挡位并用扁平索引
  偏移访问邻居，完整不透明方块在六个邻居都遮挡时直接跳过模型。测试夹具
  （1024x1024、超采样 2、12 线程、色块材质）的 mesh 耗时：`000001` exact
  17.3-20.4 s → 5.7-5.9 s，`000002` exact 11.7 s → 0.24-0.25 s。网格统计和
  PNG SHA-256 保持不变。
- 网格页索引只包含实际含非空气方块的 page。稀疏结构不再扫描空 page，也不会因为
  包围盒跨越过多 page 而误报 `PAGE_LIMIT_EXCEEDED`；无空气场景仍走包围盒快速路径。
  `blocksVisited` 现在只统计被索引 page 中扫描过的方块，全空气网格为 0。
- `render --stream-mesh` 按 32 页一块构建网格并立即渲染，不再保留完整 Mesh。
  1024x1024、超采样 2、12 线程、色块材质下，`000001` exact 峰值从 7.16 GB 降到
  425 MB，`000002` exact 从 497 MB 降到 182 MB，PNG SHA-256 不变。该模式不能与
  `--lod auto` 同用；多视角会为每个视角重新构建网格。
- 纹理采样按面提前解析纹理并内联采样器，UV 在 `0..1` 内走无回绕路径；合成的
  16x16 采样微基准中 nearest/bilinear 吞吐提升 1.7-2.7 倍。
- 有完整 mesh 时多视角并行渲染，按 `--threads` 预算拆分线程；CLI 和 `serve`
  都保留请求顺序，但每个并发视角各自持有 tile buffer。
- `serve` 在请求带 `input.hash` 且缓存命中时跳过文件读取和重新哈希；
  `supervise` 会把路由用的 hash 注入请求，因此重复输入的缓存命中不再读文件。
- `serve` / `supervise` 的缓存增加估算字节预算 `--cache-bytes`，默认使用可用
  内存的一半；超出时按最旧优先淘汰，单个超大条目仍允许单独保留，避免多个超大
  mesh 同时常驻。
- 渲染瓦片按内部图约 1024 块自适应：1024x1024 内部图使用 32px，2048x2048
  保持 64px，避免 12 线程在 16-64 个 tile 上串行收尾。`000001`（77.6M
  quads，12 线程）的 256x256/超采样 1 渲染从 5.7-6.4 s 降到 3.1-3.2 s，
  512x512/超采样 1 从 4.5-4.6 s 降到 3.1-3.2 s，512x512/超采样 2 从 3.8 s
  降到 3.2 s，1024x1024/超采样 1 从 3.7 s 降到 3.2 s；RGBA 不变，`tiles`
  不随线程数变化。
- 光栅化器按有无纹理分别单态化三角形循环，无纹理路径去掉每像素纹理采样
  分支和 UV 插值；`000001`（0 个纹理三角形）的 1024x1024/超采样 2 渲染从
  4.1 s 降到 3.9 s，输出不变。
- 网格页容量改为按最近几页的 quad/非空气方块中位数估算并留 15% 余量，扩容时
  只增加 25%（不再按 Vec 倍增），明显低于估算的页在收尾时收缩。`000001` 的
  mesh 从 4.0-4.3 s 降到 3.1-3.2 s，常驻 mesh 从 10.7 GB 降到 7.9 GB；
  `000002` 从 310 MB 降到 261 MB，mesh 约 0.22 s。
- release 构建启用 thin LTO 和单 codegen unit。测试机上 `000001` 的 mesh 与
  render 约快 4-5%，`000002` 的 parse 约快 20%；release 构建时间相应增加。
- `--lod auto` 在构建前先抽样 128 个 page 估算 quad 数，只有估算明显超过预算时
  才用计数模式精确确认；计数复用页缓存和剔除逻辑，但不分配顶点、AO 和四边形。
  这样不会再为注定失败的 exact 网格付完整构建成本：`000001` 的 auto mesh 从
  5.0-5.2 s 降到 3.6-3.7 s，最终 factor 和输出不变；`000002` 这类可精确放下的
  场景多付约 30 ms 采样。

## [0.2.0] - 2026-10-25

### Added

- 支持 macOS 平台（Apple Silicon `aarch64-apple-darwin` 与 Intel `x86_64-apple-darwin`）。
- CLI 在 macOS 上通过 `sysctl` 和 Mach VM statistics 自动检测物理内存与可用内存容量。
- 多进程 supervisor 在 macOS 上通过 `proc_pidinfo` 监控子进程实际物理内存（RSS）并执行内存上限保护。
- `bench` 命令在 macOS 上通过 `getrusage` 报告峰值物理内存（peak RSS）。
- CI 测试矩阵和 release 工作流增加 macOS 构建目标与产物打包。
- `render` 支持在终端中直接显示图像：Kitty、iTerm2、Sixel 与半块字符协议，可通过 `--terminal` 使用并自动检测协议。

### Changed

- CPU 渲染器按扫描线与三角形边的交点裁剪每行像素跨度，并让流式渲染的投影与分箱
  和光栅化共用同一批工作线程、按投影四边形数量切块。大夹具（1024x1024、超采样 2）
  的渲染耗时：`DenseNonSolid` 271 ms → 147 ms，`Atrium` 77 ms → 40 ms，
  `Valkyrie` 73 ms → 30 ms。PNG 输出保持逐字节一致；`pixelsTested` 改为统计行裁剪后
  实际测试的片段数。
- 多线程渲染进一步优化：SSAA 降采样、网格页投影、LOD 聚合和并行网格构建按核数扩展，
  大场景与扁平结构的多核利用率更高。
- 网格内存占用下降：`Vertex` 从 36 字节降到 16 字节，`Quad` 从 148 字节降到 88 字节
  （约 -40% 几何内存）；`normal`、`color`、`texture`、`shade`、`ao` 从顶点移到四边形。
  这是一次公开 API 变更，外部代码需要改读 `Quad` 上的对应字段。

### Fixed

- supervisor 在检查内存上限前先采样 worker RSS，避免延迟一个采样周期才触发内存保护。

## [0.1.2] - 2026-10-25

### Fixed

- MSI 显式设置 `ALLUSERS=2` 和 `MSIINSTALLPERUSER=1`：即使安装程序从管理员终端
  启动，也按用户上下文安装，文件写入用户目录、`PATH` 写入当前用户，卸载后不残留。
- CI 增加 MSI 安装/卸载冒烟测试，验证安装目录、按用户注册、`PATH` 条目和文件清理。

## [0.1.1] - 2026-10-25

### Added

- Windows 提供按用户安装的 MSI：安装到 `%LOCALAPPDATA%\Programs\Blockscope`，
  自动把目录加入用户 `PATH`，卸载时移除该条目；支持
  `msiexec /i <msi> /qn` 静默安装。
- CI 每次推送都会构建 MSI 作为校验产物；release 工作流为 `v*` 标签上传
  `blockscope-v<version>-x86_64-pc-windows-msvc.msi` 及 `.sha256`。

### Changed

- Windows 安装文档改为优先使用 MSI，便携 zip 保留为备选。

## [0.1.0] - 2026-10-25

当前 workspace 版本的首个公开快照。

### Added

- `.litematic` v1-v7 解析：metadata、regions、palette、packed block states、
  block entities、entities 和 pending ticks。
- 规范 Scene IR、材料统计、诊断、稳定 manifest、`inputHash` 和 `sceneHash`。
- 内置色块 catalog，支持常见方块族、partial shapes、流体和静态方块实体。
- 资源包材质：blockstate/model、parent 链、multipart、UV、旋转、tint、
  cutout/translucent、PNG 贴图和 overlay。
- 箱子 body/lid/lock 模型和 entity 贴图。
- 分页网格、面剔除、环境光遮蔽、OBJ/PLY 导出。
- CPU 正交相机、tile 光栅化、`flat-v1` / `simple-ao-v1` 光照、超采样 1-4、
  多视角和 PNG 输出。
- LOD 固定因子 `2..=16` 和 `--lod auto` 内存预算降级。
- `inspect`、`validate`、`stats`、`mesh`、`render`、`bench`、`materials`、
  `capacity`、`serve` 和 `supervise` 命令。
- stdio newline-delimited JSON 协议 v1，以及 supervisor 的队列、超时、内存
  上限和 worker 池。
- 容量检测、mesh/render 上限、稳定错误码和 Docker 镜像。
- 黄金 manifest/PNG 回归测试、并发测试、协议测试和真实文件可选测试。
- 面向用户的 README、贡献指南、行为准则和本变更日志。
- `docs/user` 中文用户文档和 `docs/user` 英文用户文档。
- 受限文件读取：输入必须是普通文件，并在读取前检查大小上限；目录、FIFO、
  设备和超限文件会直接返回错误。
- 线程上限回归测试、非 ASCII 背景回归测试和协议错误可重试性测试。
- `crates/cli/src/commands/` 命令模块，拆分 `main.rs`。
- `crates/render/src/rasterizer/stream.rs` 和 `downsample.rs`，拆分
  `rasterizer.rs`。
- `.github/workflows/release.yml`：推送 `v*` 标签时校验标签与 workspace
  版本一致，按 `CHANGELOG.md` 创建 GitHub Release，并上传 Windows x86_64、
  Linux x86_64/aarch64 预编译二进制及 `.sha256` 校验文件。

### Changed

- 项目更名为 `Blockscope`（此前为 `Litematic-image-render`），定位为通用
  Litematic 图像渲染引擎；用户文档不再以 QQBot 为产品前提。
- CLI 包更名为 `blockscope-cli`，二进制由 `renderd` 更名为 `blockscope`。
- 设计文档更名为 `blockscope-engineering-design.md`，并标注为历史稿。
- mesh、LOD、`serve` 和 `supervise` 的 worker/rasterizer 线程数统一限制为最多
  256；超限请求返回 `INVALID_RENDER_OPTIONS`。
- `supervise` 对 `INVALID_REQUEST` 返回 `retryable: false`，与协议文档一致。
- `supervise` 的输入哈希计算从 stdin 读取线程移到主调度循环，避免阻塞协议读取。
- 清理未使用的 `thiserror` 依赖和重复的 `flate2` dev-dependency。
- 对齐渲染并行度、同状态面剔除、纹理限制和协议错误码文档。
- `docs/engine-protocol.md` 标记协议 v1 已实现。
- 用户文档的安装章节优先提供预编译二进制下载，源码构建标记为开发用途。
- README 增加 GitHub Releases 下载入口，并写明支持的平台架构。
- 根 README 精简为文档导航、贡献入口和许可证说明。

### Fixed

- 修复 `Rgba::from_hex` 在收到多字节非 ASCII 颜色时按字节切片导致的 panic。
- 修复超大 `threads` 请求可能创建海量 scoped 线程并导致 worker 崩溃的问题。
- 修复 `serve`、CLI 和 `supervise` 在解析器限制之前读取整个文件的问题。
- 修复 `supervise` 在 FIFO、设备文件或超大文件上阻塞 stdin 读取线程的问题。
- 修复 `INVALID_REQUEST` 被 supervisor 错误标记为可重试的问题。

### Security

- 默认限制输入大小、解压大小、区域数量、体积、网格、像素和线程数。
- 资源包和 Minecraft 客户端资产不随仓库分发。

# 分带 PNG 输出实施计划 V1

**状态**　RB1 至 RB10 已完成并通过验收，见[测量记录](../docs/performance.md#banded-cpu-png)。代码基线为 `2519f09`。

[分带输出规格](row-band-output-spec.md) · [能力划分](projection-memory-and-dda-capability-map.md) · [执行清单](todo.md#分带输出与分层-dda-v1) · [下游 DDA 计划](hierarchical-dda-backend-plan.md)

## 交付目标和依赖

离线单视角 `render --backend cpu --band-rows B` 把最终行直接交给 PNG 编码器。
同一构建、同一组参数去掉带高就是对照。文件、解码像素、逻辑统计都须相同。
现有整帧 API 和未指定带高的调用方沿用原路径。此模块可单独发布。

| 检查点 | 任务和顺序 | 通过证据 |
| --- | --- | --- |
| A　行与文件 | RB1 → RB2 → RB3 | 合成行能生成与现有写入器完全相同的文件。失败时原文件不变 |
| B　CPU 图像 | RB4 → RB5 → RB6 | 同一场景的表模式、逐页模式及强制透明溢写均通过对照 |
| C　命令行 | RB7 → RB8，接入前 A 和 B 都要通过 | 单视角文件路径可用，冲突参数在读取输入前被拒绝 |
| D　独立验收 | RB9 → RB10 | 字节、统计、分配上限、错误清理和工作区检查有结果后，才开放 DDA 实施 |

按 A、B、C、D 交付。先验证编码可行性。RB1 的接口固定后，RB4 的像素工作可与
RB2 的编码工作并行。RB7 可单独验证。涉及同一模块导出或 CLI 分发的接线由后续任务统一完成。
每项先写可观察的失败用例，再补实现。下列新增测试名是计划中的目标，执行时须确认实际命中用例。

## 设计决定

**一条行交付路径。** `BandLayout` 校验输出宽高 W、H，超采样倍数 S 和带高 B，
产生全图输出区间和对应的内部采样区间。
CPU 和后续 DDA 各自生成一带，借用 RGBA8 切片，同步交付给受顺序检查的接收方。
接收方仅知道尺寸、起始行、行数和字节。提交完 H 行后消费接收方并结束一次。
渲染器分别返回自己的统计。CLI 在文件替换成功后才发布结果。原有
[`StreamingRenderer::finish()`](../crates/render/src/rasterizer/stream.rs) 和
[`write_png`](../crates/render/src/png.rs) 保持原签名，作为对照路径。

**兼容现有 PNG。** [已有探测](todo.md#v1-specification-review-2026-12-11)发现直接使用
`png 0.18.1` 的流写入器会同时改变 IDAT 分块和压缩数据。计划用可定位的同目录临时文件，
按当前非交错 RGBA8 布局写入。预留单个 IDAT 的长度，逐行滤波并持续压缩，
结束后写校验值、回填长度、返回文件尾写 IEND。按现有 4096 单边上限，一张 RGBA8 图的
过滤前数据加每行标记至多 67,112,960 字节，远小于单块上限。仍校验实际压缩长度和偏移。
压缩器和上一行跨带保留，禁止在带边界刷新压缩流或分配整图大小的缓冲。

**投影一次，按带读取。** 两种网格输入都按页序进入同一个分带渲染器。
[`push_page_quads`](../crates/render/src/rasterizer/project.rs) 仍负责几何、精度和投影统计。
不透明与镂空图元按覆盖带有序暂存，超过共享容量后落盘。透明图元沿用全图
[透明存储](../crates/render/src/rasterizer/spill.rs)，仅在当前带解析有关 tile。
此选择避免每带重建场景，代价是跨带图元可能多次读写。记录磁盘放大和重读成本。

**保持全图坐标。** 用全图尺寸选 `effective_tile_size`，再把全图 tile 与带的内部行区间相交。
保留全局编号、采样中心、投影点和排序键。每次只有一个活动带。直接写入该带的内部
RGBA8 切片，避免 `copy_tile` 再分配一份 tile。先量化后按原顺序降采样。

**依赖范围。** 计划让 `blockscope-render` 直接引用工作区已有的 `flate2`，用其 zlib 与 CRC 接口。
CLI 的 `tempfile` 从开发依赖移到运行依赖。两者已在锁文件中，计划不引入新的包或版本。
这两处直接依赖调整已随计划确认。

## A　行与文件

以下文件以仓库根目录为起点，`R/`、`C/`、`M/` 分别简写 `crates/render/`、
`crates/cli/`、`crates/mesh/`。文件列表含拟新增文件。S 表示 1 至 2 个文件，M 表示 3 至 5 个文件。

### RB1 行序和尺寸校验

**依赖**　无。**范围**　M，`R/src/lib.rs`、`R/src/band.rs`、`R/tests/band_rows.rs`。

实现带区间迭代器和同步行接收接口。用计数接收方验证非整除末带、B = 1、B = H、S = 1 至 4。
拒绝 B = 0、B > H、尺寸乘加溢出、非连续区间、长度不符和提前结束。失败后不得再交付。
使用所有权阻止重复完成，或在状态机中显式拒绝。

**验证**　`cargo test --locked -p blockscope-render --test band_rows`。逐行标号必须刚好覆盖
0 到 H−1，每个内部采样行也只出现一次。

### RB2 验证有界编码的文件一致性

**依赖**　RB1。**范围**　M，`R/Cargo.toml`、`Cargo.lock`、`R/src/band.rs`、
`R/src/band/png.rs`、`R/tests/band_png.rs`。

在 `band` 子模块内实现仅支持 RGBA8 的编码器，经 RB1 的接口提供给调用方。
对照锁定版本的 Adaptive 策略，按 Up、Sub、Avg、Paeth 顺序比较有符号残差的绝对值和，
非零同分取后者，首次零分即结束。每行先写滤波标记再写残差，复用同一个默认压缩级别的
`ZlibEncoder`，只在全图结束后 finish。CRC 覆盖块类型和实际写出的负载，长度只计负载。

**验证**　`cargo test --locked -p blockscope-render --test band_png`。用纯白、全透明、
相邻行相同、滤波同分及固定种子高熵图对照旧写入器。检查完整字节、解码像素、块边界、
IDAT 拼接数据和 CRC。跨 4 KiB、跨带边界和最后一个短带都必须通过。失败时定位首个差异，
保留原 golden 和标准。

### RB3 文件提交与故障清理

**依赖**　RB2。**范围**　M，`C/Cargo.toml`、`C/src/commands/render.rs`、
`C/src/commands/render/output.rs`、`R/src/band/png.rs`、`Cargo.lock`。

CLI 用 `NamedTempFile::new_in` 在目标目录创建独占临时文件，裸文件名以当前目录为父目录。
编码、回填和刷新全部成功后再用 `persist` 提交。遇错关闭句柄，清理本次临时文件，保留已有目标。
编码、临时存储、目标替换分别报告 `PNG_ENCODE_FAILED`、`TEMP_STORAGE_FAILED`、
`IO_ERROR`。保留首个错误，不能让清理错误将其覆盖。

**验证**　`cargo test --locked -p blockscope-cli --bin blockscope band_output` 和
`cargo test --locked -p blockscope-render --test band_png`。注入短写后失败、seek 或
finish 失败、flush 失败、无空间及替换失败。对已有哨兵文件和原本不存在的目标分别检查，
同时验证成功覆盖。检查点 A 要求首个错误能传回且无残留文件。

## B　CPU 图像

### RB4 只为当前带分配像素

**依赖**　RB1。**范围**　M，`R/src/rasterizer.rs`、`R/src/rasterizer/band.rs`、
`R/src/rasterizer/band/pixels.rs`、`R/src/rasterizer/stream.rs`、`R/src/rasterizer/downsample.rs`。

将分带光栅模块和可复用的像素处理函数设为 crate 内可见。以全图相机和全图 tile 网格为基准，
对每个相交的 tile 仅分配被带覆盖的行。
复用 `TileBuffer`，每个工作线程独占一片。把原来的量化逻辑提取为可直接写入目标切片的函数，
保持整帧调用行为。以带的局部高度调用原降采样核，不重新拟合或平移投影。
测试先用空场景、背景及已知颜色深度样本验证行序、短带、非对齐的 tile 和 S = 1 的直接交付。

**验证**　`cargo test --locked -p blockscope-render --lib band`，并运行
`cargo test --locked -p blockscope-render --test render`。包含 S = 2、四个样本中仅一个红色
A8 = 1 的用例，最终字节须为 `(255,0,0,0)`。

### RB5 有序暂存不透明和镂空图元

**依赖**　RB4。**范围**　M，`R/src/rasterizer/band.rs`、`R/src/rasterizer/band/store.rs`、
`R/src/rasterizer/band/project.rs`、`R/src/rasterizer/bin.rs`、`R/src/rasterizer/band/tests.rs`。

复用原投影，按页及页内提交次序把图元分发到相交带。用实际投影后精度计算保守的行范围，
裁剪到图像，exact 保留 f64，fast 保留 f32。同一图元每带至多一份。全局投影统计只合并一次。
暂存的初始共享额度取现有透明记录预算乘单条记录字节数，独立计量两类内存。
超限时按原序转存至私有临时目录的带文件，复用固定数量的写缓冲和文件句柄。
重放按定长记录分批读回，用批内索引分箱，保留深度缓冲直至本带完成。
按字段编码，不写 Rust 结构体内存。检查记录长度、索引、短读和空间不足。

**验证**　`cargo test --locked -p blockscope-render --lib band`。同一组跨带斜面、
共面遮挡和镂空纹理分别在内存、极小暂存预算及多批输入下与整帧对照。检查每个图元的
相交带集合、等深先后顺序、像素计数、错误清理和暂存字节，不能把完整网格留到重放时。

### RB6 合并透明层与全图统计

**依赖**　RB5、RB2。**范围**　M，`R/src/rasterizer/band.rs`、`R/src/rasterizer/stream.rs`、
`R/src/rasterizer/spill.rs`、`R/src/band.rs`、`R/tests/band_render.rs`。

透明三角形只向既有存储提交一次。内存分支使用全图 tile 的候选顺序，溢写分支按全局编号
读取相交桶，筛出当前 tile。两者复用同一远到近排序及原序号决胜规则，沿用原深度测试。
桶跨带时允许重读，不能把已裁剪的上一带像素混入下一带。使用全图逻辑 tile 数，
`pixelsTested` 和 `pixelsWritten` 仅累加各片实际计数。经 `R/src/band.rs` 已有入口
提供接收有序页批并向行接收方交付的 CPU 渲染器，结束时仅返回统计。

**验证**　`cargo test --locked -p blockscope-render --test band_render`。
对照表模式、按页提交和透明预算为 1 的实际溢写。场景包括相交与等深透明面、横跨
4×4 tile 桶的斜面及背景。通过路径记录确认两个透明分支均执行，检查点 B 要求全图
`RenderStatistics` 和 RGBA8 相等。原 `render` 测试的三组流式对照继续通过。

## C　命令行

### RB7 让网格生产方能在接收失败时停止

**依赖**　无，可独立完成。**范围**　M，`M/src/builder/stream.rs`、`M/src/builder.rs`、
`M/src/lib.rs`、`M/tests/builder.rs`、`C/src/runtime.rs`。

当前 [owned 回调](../crates/mesh/src/builder/stream.rs) 返回 `()`，无法通知生产方停止。
让共用循环支持可中止的回调，增加接受 `ControlFlow` 的入口。已有入口委托给该循环并总是继续。
一旦接收方失败，保留其原始错误，不再构建下一批，也不报告全部完成。网格自身错误仍独立传递。

**验证**　`cargo test --locked -p blockscope-mesh --test builder --test progress`。
使用超过两个批次的非空场景，首批失败后检查下游调用、进度和后续页构建计数。
正常路径的页顺序、统计、资源限制及旧接口测试保持一致。CLI 侧共用原有材质与颜色目录分派，
用 `cargo check --locked -p blockscope-cli` 验证适配器。

### RB8 接入单视角 CPU 文件输出

**依赖**　RB3、RB6、RB7。**范围**　M，`C/src/commands/render.rs`、
`C/src/commands/render/band.rs`、`C/src/commands/render/output.rs`、
`C/tests/band_output.rs`、`C/tests/signs.rs`。

把输出相关辅助函数放入子模块，缩短现有 `run`。在读取输入及终端初始化前检查带高、
后端、视角和文件选项。未给带高时保留原分发。显式 CPU 分带在现有网格选择点接入，
流式路径使用 RB7 的可中止回调，完整网格路径按原顺序借用页、合并纹理及 `render_bounds`。
网格统计和图像统计分开，复用 `ViewResult` 的元数据和 JSON 输出，不构造占位整帧。

**验证**　`cargo test --locked -p blockscope-cli --test band_output --test cli --test signs`。
带高非法、默认 auto、GPU、两个视角、每种终端选项或 `--no-file` 与分带组合时，
即使输入路径不存在也必须先报 `INVALID_RENDER_OPTIONS`，退出 2。对照单角度 `--views`、
网格 auto/on/off、实体、现代两面和旧版文字，只有 `Text2` 的用例以 off 为文字对照。
检查点 C 包括失败无成功 JSON 和哨兵文件不变。

## D　独立验收

### RB9 一致性矩阵和分配计量

**依赖**　RB8。**范围**　M，`R/tests/band_render.rs`、`R/tests/band_png.rs`、
`R/src/rasterizer/band/pixels.rs`、`R/src/band/png.rs`、`C/tests/band_output.rs`。

在 257×131 合成图上交叉比较 B ∈ {1,7,64,131}、S ∈ {1,2,3,4}、线程 1/4、exact/fast。
同精度、同输入、同几何选项逐项比较。覆盖纹理、透明和半透明背景、实体、空图、溢写及末带。
对当前带各线程的像素分配按容量跟踪申请、复用和释放，用同时存活高水位检验上限。
编码器、排队、暂存图元、完整网格和进程峰值分开记。量测路径不在生产 JSON 中添加字段。

**验证**　运行下方回归命令。W = 1024、S = 2、B = 64 时依次取 H = 257、1024、2048，
三组像素上限均为 `28 × W × B × S² + 4 × W × B = 7,602,176` 字节。
编码与排队缓冲容量上限与 H 无关。另验 4096²、S = 1、B = 64 的 8 MiB 上限。
检查每一组至少实际执行一次，禁止以 RSS 估算替代像素计量。

### RB10 记录性能与兼容性结果

**依赖**　RB9。**范围**　M，`docs/rendering.md`、`docs/performance.md`、
`docs/user/cli.md`、`docs/zh/user/cli.md`、`tasks/todo.md`。

以相同 release 构建、合成输入、固定视角和线程数，交替运行原 CPU 与分带 CPU，
分别记录冷启动与重复运行的耗时、像素高水位、峰值驻留内存、临时文件峰值和累计读写量。
对每个 B 报告图元重放量与时间。注明实体可触发完整网格、整帧消费方仍保留 `4WH`，
以及 `--band-rows` 和 `--stream-mesh` 的区别。只发布实际测得的数字。

**验证**　执行下面的回归、构建和项目检查，复核 CLI 帮助与文档。检查点 D 要求 A 至 C
的证据齐全、RB9 的所有约束满足、既有 golden 零改动、错误分支通过，且分带模块不依赖 DDA。
有未解释的文件差异、计数翻倍或超限时，保留失败样例，在该模块修复后再开始 DDA。

```sh
cargo test --locked -p blockscope-render --test band_rows --test band_png --test band_render
cargo test --locked -p blockscope-render --test render --test golden_png --test golden_textures
cargo test --locked -p blockscope-cli --test band_output --test cli --test signs
cargo test --locked -p blockscope-mesh --test builder --test progress
cargo build --locked --workspace
cargo build --locked --release -p blockscope-cli
cargo xtask check
git diff --exit-code -- fixtures/golden
```

## 风险与处置

| 风险 | 发现方式与处置 |
| --- | --- |
| 编码库升级后默认滤波或结束行为变化 | RB2 比较首个不同的行、压缩字节和块。锁定问题来源，保持旧基准 |
| 极小 B 放大磁盘读写或耗尽句柄 | RB5 限制打开文件与缓冲总量，RB10 报告放大倍数。资源不足时清理并返回原错误 |
| 裁剪移动采样位置或重复计数 | RB4、RB6 比对非整除带与跨桶透明层。保持全图 tile 编号和投影统计的单一来源 |
| 中途失败覆盖用户文件 | RB3、RB8 按阶段注入故障，替换是最终成功步骤。原路径可通过省略带高继续使用 |

**已确认**　直接依赖调整和按带暂存的磁盘取舍已获批准。性能以实测为准。

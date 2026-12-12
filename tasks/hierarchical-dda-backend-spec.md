# 分层 DDA 渲染后端规格 V1

**模块** `hierarchical-dda-backend` · **状态** V1 实验后端已实现，私有故宫场景未验证 · 2026-12-12

[能力划分](projection-memory-and-dda-capability-map.md) · [分带输出契约](row-band-output-spec.md) · 代码基线 `2519f09`

## 目标

为大型投影提供一个显式选择的实验性 CPU 后端。每个内部像素沿正交相机射线用
DDA（Digital Differential Analyzer）遍历体素，跳过空区，对实际模型表面求交。
验证能否减少全场景几何准备的时间和峰值内存，同时保留方块细节。现有故宫数据中
2.77 亿个三角形是光栅路径的测量值。DDA 的[合成场景实测](../docs/performance.md#hierarchical-dda)单独记录。

分带输出先独立通过验收。DDA 只复用其行交付和文件约定，独立于三角形光栅器。
不修改默认后端选择、现有 GPU 路径和服务协议。以下接口由 [DDA 实施计划](hierarchical-dda-backend-plan.md)跟踪，基线版本尚未提供。

## 调用约定

- 仅离线 `blockscope render <file> --backend dda --output out.png` 选择本后端。
  选择在 CLI 解析，`auto` 永不隐式选择 DDA。共享的 [RenderBackend](../crates/render/src/backend.rs)
  和现有 `RenderOutput` 调用者不需要理解新取值。
- 单视角、只写 PNG。支持现有相机、背景、两种光照、颜色目录或材质快照、nearest/linear、
  S = 1 至 4 和线程选项。`--band-rows` 默认 `min(64,H)`，显式值及文件失败行为遵循分带契约。
  令 W、H 为输出宽高，B 为带高，S 为超采样倍数。DDA 直接交付行，沿用分带规格的
  像素容量上限。B = H 时允许当前带覆盖整图，禁止额外的整帧副本、完整场景网格或全图命中列表。
- 精度必须为 `exact`，网格流式选项必须为 `auto`，两者均可省略。`--precision fast`、
  `--stream-mesh on` 或 `off`、
  `--greedy-mesh`、`--quantize-mesh`、多视角、任何终端选项或 `--no-file`
  在读入文件前以 `INVALID_RENDER_OPTIONS` 退出 2，指出冲突选项。
- 成功时人类可读输出标明实验 DDA。仅本模式的 `--json` 返回一个对象，
  至少含 `backendUsed="dda"`、`width`、`height`、`supersample`、`bandRows`、
  `ignoredBlockEntityNbt`、`rays`、`sectionsSkipped`、`cellsVisited`、`indexBytes`。
  计数是整次渲染的总数。每条射线完全跨过一个空区段计一次跳过，进入单体素检查计一次访问。
  字节数是索引存活容量峰值，内部射线数须等于 `W × H × S²`。
  不把方块数或命中数当作光栅三角形数。原有后端的 JSON 结构与取值保持原状。

## 内容覆盖与失败行为

V1 以解码后的 [Scene](../crates/scene/src/scene.rs) 为准。按下表检查所有区域，
在准备索引或创建输出前决定整张图是否可渲染。不能依据遮挡或预计不可见就跳过检查。

| 输入 | DDA V1 结果 |
| --- | --- |
| 只有方块状态，包括没有方块实体记录的箱子、告示牌板面等 | 使用现有方块模型、材质和诊断。支持普通立方体、局部或旋转模型、镂空、液体、含水方块和透明层 |
| 任一 `region.entities` 非空，包括掉落物、展示实体、未知实体 | 拒绝，原因 `entity`。不生成占位图形，不只画方块 |
| 方块实体含 `front_text`、`back_text` 或旧版 `Text1` 至 `Text4` 任一键，即使值为空 | 拒绝，原因 `sign_text`。覆盖背面文字和只有旧版第二至四行的情况 |
| 其余任一保留的 `region.block_entities` 记录，包括看似静态的箱子、空记录或未知类型 | 拒绝，原因 `block_entity`。V1 不猜测哪些 NBT 可以省略 |
| 用户显式指定现有 `--ignore-block-entity-nbt` | 沿用解码器跳过方块实体及文字的行为，保留方块模型。仍检查解码后保留的普通实体。stderr 明示省略范围，JSON 标记为 true。未指定时为 false |
| 缺失资源或不可表示的模型 | 复用材质目录已选定的替代模型和诊断。有效的普通模型均须支持。若解析结果带非有限顶点、法线或无法定位的面引用，以 `model` 拒绝，禁止临时替成立方体 |

同一输入含多种不支持内容时按 `entity`、`sign_text`、`block_entity`、`model` 顺序报告首类，
同类取 `Scene.regions` 及保留记录的向量顺序，模型按区域内调色板顺序。
[解码器](../crates/litematic/src/data.rs)会丢弃越界记录，同位置的方块实体保留最后一项并按位置排序。
诊断不能依赖原文件中的字节顺序。错误前缀为 CLI 诊断
`DDA_UNSUPPORTED_CONTENT`，含原因、区域和记录位置或状态标识，提示改用
`--backend cpu --stream-mesh off`、保留 NBT 并提供所需资源。退出 2，stderr 报错，
无成功 JSON，不创建或改写目标。
不得自动添加忽略参数、部分出图或静默切换后端。已有解析错误、警告和资源错误沿用原语义。
显式关闭网格流式处理会进入[完整网格准备](../crates/cli/src/runtime.rs)。基线的
[文字检测](../crates/entity-mesh/src/sign.rs)只检查现代两面和旧版 `Text1`，因此不能把默认
流式路径当成仅有 `Text2` 至 `Text4` 时的参考。此处不改变原有后端的选择逻辑。

显式忽略 NBT 时，[现有解码器](../crates/nbt/src/decode.rs)还允许在截断的
`TileEntities` 中止读取。提示必须说明其后记录可能未读到。任何使用该参数的结果
都按省略内容处理，不用于完整场景验收。未显式忽略时仍按原规则拒绝截断输入。

## 体素、相机和几何

1. 世界坐标按欧几里得除法映射到 `16³` 区段，各有局部调色板和 64 个 `4³` 子块的占用位。
   沿用 [SceneBlockView](../crates/mesh/src/view.rs) 的后区域覆盖规则，包括后写空气。
   不依赖空气的调色板序号，不按整个世界包围盒分配稠密网格。
2. 使用 `Scene.bounds` 拟合与方块 CPU 基线相同的 [Camera](../crates/render/src/camera.rs)。
   越界表面仅扩展射线遍历范围，不能改变构图。反解全图内部像素中心 `(x+0.5,y+0.5)`。
   射线沿相机 forward 从场景前方向后，距离递增。
   零方向分量不参与除法或步进。负坐标、从边界进入以及同时跨两轴或三轴时，
   先处理边界接触的候选面，再同时推进所有并列轴。射线与格面重合时沿途检查两侧，
   与格棱重合时同理覆盖四侧。每步必须推进或终止。
3. 只跳过能证明没有可命中表面的空间。候选范围须覆盖伸出本体素、跨子块、跨区段及
   超出原始场景盒的模型。同一面在多个单元出现只命中一次，未证实更近区域为空前不能提前结束。
4. 保持[方块建模](../crates/mesh/src/builder.rs)的邻面剔除、法线、AO、Q12 纹理坐标、染色和
   [流体高度](../crates/mesh/src/builder/fluid.rs)。按已解析四边形的 `012`、`023` 两个三角形
   求交和插值。与 CPU 一样，仅当四边形保存的法线与 forward 点积小于零时才参与测试，
   斜液面也用保存的面法线。排除投影面积绝对值小于 `1e-12` 的退化三角形，
   其余使用包含边界的三角形测试。不得用占用盒代替真实表面。
5. 保留解码、纹理、像素、线程、页数和坐标限制。区段、越界面引用、索引字节与工作区的乘加
   在分配前检查。V1 将索引、构建暂存和全部线程的求交工作区合计上限设为
   `400 × mesh_limits(false).max_quads` 字节，复用[现有容量估算](../crates/cli/src/capacity.rs)
   的 400 字节口径。实际按分配容量计费，场景、纹理与分带像素另报。超过上限以
   `MESH_LIMIT_EXCEEDED` 退出 2，页数超限用 `PAGE_LIMIT_EXCEEDED`，坐标越界用
   `COORDINATE_OVERFLOW`。不截断场景。`--force-limits` 取消本项字节预算和现有页数限制，
   不将 `usize::MAX` 乘以 400，仍检查实际容量计算、分配失败、内容和[固定上限](../docs/zh/user/limits.md)。

## 单条射线的透明语义

目前 [CPU 投影](../crates/render/src/rasterizer/project.rs)用三角形三个顶点的平均深度作键，
[每个 tile](../crates/render/src/rasterizer/stream.rs) 从远到近混合，等键保持提交次序。
两个透明面相交时，同一三角形在不同像素上的实际前后关系可能相反。DDA 使用每个样本的交点深度。

- 按材质采样、染色和光照后的直通 RGBA 计算，沿用 [CPU 的层规则](../crates/render/src/rasterizer/tile.rs)。
  Cutout 的 alpha 小于 0.5 时穿过，等于或高于 0.5 时像 Opaque 一样终止，
  保留采样 alpha。取最近的终止面，同深度取原始提交顺序中最早的面。
- 仅混合严格位于终止面前的 Translucent 命中。由近到远排序，等深按原始提交的逆序，
  使叠放次序与从远到近的 source-over 一致。以未合并网格为序，依次为页原点的
  `(x,y,z)` 字典序、场景区域序号、页内 `(y,z,x)`、流体面再模型面、各自的发射顺序、
  `012` 再 `023`。同一四边形共享对角线只计 `012` 一次。不同面的同深度命中不能合并。
- 初始预乘颜色 `C=0`、累计 alpha `A=0`、剩余透射率 `T=1`。每层直通颜色 `c`、
  alpha `a` 依次更新 `C += T·a·c`、`A += T·a`、`T *= 1-a`。零 alpha 无贡献，
  只有 T 为零、到达最近终止面或场景遍历结束时才能停止，禁止用近似阈值丢掉远层。
  最后按相同公式加入一次终止面，无终止面则加入一次背景。A 非零时输出 `(C/A,A)`，
  否则全零。执行与分带契约相同的量化和降采样。
- 手算样例为透明背景、近红远蓝、两层 alpha 都是 0.5。预乘结果为
  `(0.5,0,0.25,0.75)`，RGBA8 应为 `(170,0,85,191)`。交换深度应为
  `(85,0,170,191)`。若两层之间有不透明绿色，结果为 `(128,128,0,255)`。
  这些值用于直接浮点合成测试，纹理中的 `128/255` 另按实际值计算。

## 验收与判定

以下是 V1 的通过条件。实测结果见[验收记录](todo.md#分带输出与分层-dda-v1)。

| 对比 | 判定 |
| --- | --- |
| 相同构建、输入和视角的 DDA，改变线程数、带高、开启或关闭层次跳空 | 最终 RGBA8 和 PNG 文件字节完全相同。加速前后每条射线的有效命中顺序及终止面相同 |
| DDA 与独立参考射线 | 小场景直接枚举现有未合并网格的全部候选面，用独立的 f64 求交及从远到近 source-over，不复用 DDA 遍历、占用位或合成函数。逐样本验证命中身份、顺序和遮挡。最终每通道最大绝对差 ≤ 1，`A8 > 0` 覆盖差为 0 |
| DDA 与相同配置的 CPU exact | 对照解码后的 RGBA8。普通像素每通道最大绝对差 ≤ 1，覆盖差为 0。仅允许下列有独立证据的透明层差异 |
| 既有 CPU 开启分带与关闭分带 | 执行[分带规格](row-band-output-spec.md)的逐字节规则，DDA 容差不适用 |

一个输出像素只要任一通道不同就计一次。按单张图报告差异数及其占 `W×H` 的比例、
各通道最大绝对差、覆盖差和最大差异坐标，同时保留未排除任何像素的原始结果。
合成用例的例外集合须在读取 DDA 结果前，由独立参考和 CPU 轨迹按内部样本生成。

1. 相同的可见透明面，在三角形平均深度与实际命中深度下产生不同的混合顺序。
2. CPU 的闭边测试在同一个透明四边形的共享对角线上混合了两次，参考仅混合一次。
3. CPU exact 的透明三角形也会把投影后的坐标和深度存为 f32，排序键保留 f64。
   固定其他条件，仅把这些顶点从 f64 往返 f32，须能复现相应的边缘覆盖、纹理采样
   或深度比较变化。只因靠近边缘或深度相近而推测有舍入误差，不能作为例外。

记录每个标记样本的输出坐标、面标识和重放证据。只对证明确有差异的样本放宽 CPU 对照，
同一像素的其余样本仍需通过。独立射线基准没有例外。分别报告三类数量和去重后的并集。
丢面、额外命中、错 UV、遮挡错误和未解释差异均失败。
不得根据差异大小反向生成掩码，也不得以全图均值掩盖局部问题。

### 必测场景

- 空场景、长距离空区、非零空气索引、后写空气、负坐标、区段边界和极远的稀疏区域。
  对齐轴、零方向分量贴格面、过棱与过角射线都须终止。分别构造隔着整段空区的两组方块
  和同一区段内隔着空子块的两组方块。独立验证两级跳空均发生，访问格数低于逐格遍历。
- 立方体、台阶、旋转或越界模型、带 AO 的相邻方块、镂空叶片、斜水面和含水台阶。
  覆盖两种背景、光照和纹理过滤，以及透明背景下的边缘超采样。
- 按上面的手算结果验证交换近远、相交透明面、等深、遮挡、零 alpha、0.5 截断阈值两侧和
  共享对角线。加入贴近像素中心的薄透明面、与不透明面几乎等深的透明面和分属两格的
  等深边。三类例外分别要有实际触发样例，并证明误删一个面或交换可见顺序仍会失败。
- 覆盖内容表每一行，包括前面、背面、只有 `Text2`、混合实体、显式跳过 NBT、
  区域写入顺序与名称序相反、位置重复或越界、截断的 NBT、不支持模型和已有目标文件。
  验证退出码、原因和文件。文字用带字体资源的 CPU 完整网格核对，原默认路径另做回归。
- 固定场景比较线程 1 和 4、B = 1、7、H、S = 1 至 4，包含非整除的末带。
  测试注入小预算，以密集透明层和跨格面验证刚好用满可成功、少一字节即拒绝。
  同一测试启用 `--force-limits` 后应能通过预算检查，真实的容量溢出仍须失败。
  覆盖坐标越界和编码中断。失败后不得留下部分成品。

## 性能证据与范围

以同一 release 构建、机器、输入和资源哈希，比较 CPU exact 原路径、CPU 分带和 DDA。
先用可复现的合成场景确认正确性，再在具备私有输入时测故宫的 1024² 和 2048²，
S = 1、12 线程、相同客户端 jar、nearest、默认相机和光照，分带取 B = 64。
每组预热一次，三次正式运行交替顺序，记录原始数据与中位数。统一计入解析、材质、
几何或索引准备、渲染和 PNG 完成时间，另报端到端耗时、有效输出像素每秒、峰值驻留内存、
临时磁盘、索引容量和图像差异。重放的成本不能移出统计窗口。

故宫约 4.77 亿非空气格，超过默认总区域体积 2 亿格的上限。以下为**实现后**在可信的本地
私有输入上运行的一轮 PowerShell 示例，三条路径使用相同的 `--force-limits`。记录提交、
工具链、机器、全部命令及两个输入文件的 SHA-256。环境变量分别指向故宫文件与客户端 jar。

```powershell
cargo build --locked --release -p blockscope-cli
Get-FileHash -Algorithm SHA256 -LiteralPath $env:BLOCKSCOPE_CITY, $env:MINECRAFT_CLIENT_JAR
foreach ($size in 1024, 2048) {
    $common = @('render', $env:BLOCKSCOPE_CITY, '--client-jar', $env:MINECRAFT_CLIENT_JAR,
        '--width', $size, '--height', $size, '--threads', 12, '--supersample', 1,
        '--texture-filter', 'nearest', '--precision', 'exact', '--force-limits', '--json')
    & .\target\release\blockscope.exe @common --backend cpu --output "cpu-$size.png"
    & .\target\release\blockscope.exe @common --backend cpu --band-rows 64 --output "band-$size.png"
    & .\target\release\blockscope.exe @common --backend dda --band-rows 64 --output "dda-$size.png"
}
```

若原图被拒绝或私有输入不可用，记录原因，原图结论保持未验证。
只有各路径采用相同显式 NBT 忽略设置时，才能另报省略内容的对照，不能用它宣称完整场景通过。
大型图报告原始差异，并针对差异坐标局部复查。未解释的差异、超预算、缺失的故宫实测或
无稳定收益，都不足以支持切换默认后端或推进 GPU。V1 不预设加速倍数。

## 工程约束与验证命令

- Rust workspace 沿用 [AGENTS.md](../AGENTS.md) 的格式与标识符约定。
  例如 `position[0].div_euclid(16)` 与现有负坐标分页一致。
  `crates/scene`、`crates/mesh` 和 `crates/material` 提供场景及模型语义，
  `crates/render` 负责相机、独立 CPU 遍历与像素交付，`crates/cli` 负责选择和诊断。
- 独立参考、边界和混合测试放在渲染 crate，端到端及拒绝场景放在 CLI 的 `tests/`。
  下列命令覆盖相关基线与后续回归。实现后还须让新增验收用例进入工作区检查。

```sh
cargo test --locked -p blockscope-mesh --test view --test signs
cargo test --locked -p blockscope-render --test render --test golden_png --test golden_textures
cargo test --locked -p blockscope-cli --test cli --test signs
cargo test --locked -p blockscope-cli --bin blockscope prepare_scene_appends_entity_geometry_and_bounds
cargo test --locked -p blockscope-cli --test dropped_items modern_and_legacy_dropped_items_render_textured_and_deterministic_pngs
cargo test --locked -p blockscope-nbt -p blockscope-core --test decode --test region_data -- ignore_block_entity_nbt drops_out_of_bounds_block_entity duplicate_block_entity_last_wins
cargo build --locked --workspace
cargo xtask check
```

新增依赖、变更公共协议、降低图像门槛或扩大 V1 内容范围前须先确认。禁止提交私有模型、
客户端资产和资源包，禁止复制未授权实现。实体及文字求交、动画、GPU compute、页面遮挡、
贪心合并和远景 LOD 均留在本次范围外。

**已确认的取舍** V1 显式选择、仅渲染方块，遇到不支持的内容拒绝整图。
后续若支持带实体或告示牌文字的原图，须另行定义附加几何、相机范围与混合验收。

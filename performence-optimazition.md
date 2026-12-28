# Blockscope 渲染性能优化计划

**状态**　待评审，尚未实施。对应 [4K 图片与分页 3D 的共同目标](tasks/todo.md#goal加快-4k-图片导出和大场景-3d-交互)。

第一轮要回答两个问题。4K 导出偶尔多等的几秒耗在什么地方？旋转大场景时，
哪些几何数据可以少传一次，或者用更少的字节传输？先在两个真实场景上重建基线，
再用独立实验决定保留哪些改动。即使某个实验失败，也要留下可以复核的结果。

| 路径            | 用户能感受到的改善                                             | 必须保留                                                          |
| --------------- | -------------------------------------------------------------- | ----------------------------------------------------------------- |
| `cpu-image`     | 从启动 CLI 到写完 PNG 的中位时间下降，透明合成长等待更少、更短 | PNG 字节、逻辑统计、深度判定、等深顺序和错误行为                  |
| `gpu-residency` | 旋转 `000001` 时每帧上传量中位数、完整帧 P50 和 P95 都下降     | 每个采样帧零缺页，多视角 RGBA 与原 GPU 路径一致，`vss` 无可测退化 |

两条路径都要保持现有内存、显存和在途上传预算。不得靠降低分辨率、减少采样、
忽略实体或透明层、放宽精度换取提速。公开协议保持兼容，诊断数据留在本地。
交互式 LOD 涉及画质取舍，另行评审。DDA 继续显式选择。

**建议顺序**

1. **首轮**　完成 B0，优先执行 C1 和 G1，分别定位透明合成等待与每帧重复上传。A1 可以独立开展。
2. **按证据选择实验**　CPU 从 C1 进入 C2，或由 C3 决定是否做 C4。Auto 在 A1 后单独评估 A2。
   GPU 从 G1 分别进入 G2 → G3 和 G4。没有证据支持的分支记下原因，暂不实施。
3. **联合验收**　V1 对照原始基线复测，分别给出图片、Auto、3D 的结论。

## 一、已知证据与待查问题

### 图片导出

本机 `000001`，4096×4096，SS1，12 线程，26.2 纹理，nearest，CPU 流式渲染。
下表单位为秒。后两次使用独立临时目录并采样进程 I/O。四次 PNG 哈希和统计一致。

| 样本 | 进程总耗时 | 投影 | 图块绘制 | 透明合成 | 合成中未分项计时 |
| ---- | ---------: | ---: | -------: | -------: | ---------------: |
| 1    |      23.50 | 2.70 |     7.74 |     4.46 |             0.38 |
| 2    |      30.05 | 2.46 |     7.69 |    11.42 |             7.09 |
| 3    |      23.38 | 2.18 |     7.35 |     5.23 |             0.41 |
| 4    |      22.43 | 2.28 |     7.68 |     4.24 |             0.40 |

未分项时间 = `resolve − writer wait − bucket read − bucket render`。
`bucket read` 只计等待预读结果的时间。慢样本没有文件生命周期跟踪，
无法把 7.09 秒直接归到磁盘、删文件或线程创建。原始记录位于本机忽略目录
`out/perf-4k-check-20261227-210458/`，仅用于提出假设。

图块绘制在四次测量中都超过 7 秒。24.84 亿次采样测试中有 1.76 亿次写入，
要分别统计深度、镂空纹理和特殊绘制路径的拒绝量，才能估算遮挡剔除的收益。
[历史 CPU 实验](docs/zh/performance.md) 已撤回深度重排、大型缓存等方案。
[Auto 对照](tasks/existing-auto-validation-results.md) 中的选路开销只影响自动后端，
上表四次均显式选择 CPU。

### 交互渲染

以下为 Ryzen 5 5500、GTX 1650 SUPER 4 GB 上的历史记录。不同批次的数字只用来确定方向。

| 场景               |     完整帧 P50 |     完整帧 P95 | 传输特征                                            |
| ------------------ | -------------: | -------------: | --------------------------------------------------- |
| `000001`，分页溢出 |       185.8 ms |       204.3 ms | 另一次同设置测试的几何上传中位数为 978,521,732 B/帧 |
| `vss`，全驻留      | 13.21–13.67 ms | 16.91–18.33 ms | 预热后几何上传为零                                  |

来源为 [组合参数复测](tasks/todo.md#residency-cpu-path-attribution-2026-12-06)、
[深度分带扫描](docs/depth-bands-sweep-results.md) 和 [完整帧实验](docs/residency-framerate-results.md)。
当前默认值为 16 个深度带、128 MiB 在途上传阈值。已实现直接写入暂存区和绘制命令复用。
本轮测 `PageResidencySession`，避免把全量常驻方案的显存准入失败当作分页方案的限制。

## 二、实验设计与决策规则

### B0　冻结基线和对照样本

**依赖**　无。**规模**　小。**产物**　`out/` 下每次独立的运行目录和一份环境清单。

1. 记录提交号、工作区差异、Rust 工具链、构建参数、可执行文件和输入哈希、CPU、显卡、
   驱动、可用内存、有效显存预算、临时目录所在磁盘。固定材质、视角、线程和电源状态。
2. 保留基线 A 与候选 B 的独立二进制。先用同一版本交替跑 A/A 估计波动，再按 AB、BA
   轮换执行。只改变一个因素，构建、其他渲染和基准不得与计时并发。
3. 每次独立进程记录退出码、耗时、峰值工作集、私有内存、显存峰值和输出校验。
   失败、超时和慢样本都留在报告中。诊断开销单独测量，正式成绩关闭诊断。

| 工作负载     | 固定条件                                                   | 主要观察量                                   |
| ------------ | ---------------------------------------------------------- | -------------------------------------------- |
| CPU 主场景   | 上表 4K 配置，使用默认透明预算                             | 进程总耗时、合成耗时与各分项、PNG、逻辑计数  |
| CPU 对照     | 小型纯不透明、等深玻璃、镂空和实体场景，另测强制溢写与分带 | 无溢写回退、边界样本、临时文件与错误处理     |
| Auto         | 冷启动单图，384² SS1，12 线程，另测 2 线程和多视图         | 当次后端、选择耗时、进程总耗时、失败语义     |
| GPU 压力场景 | `000001`，1280×720 SS1，缓存稳定后预热 5 帧，采样 60 帧    | 完整帧 P50/P95、上传字节、缺页、驻留量、显存 |
| GPU 对照     | `vss`，同相机轨迹和画质，采样 120 帧                       | 验证全驻留、零几何上传，检测引入的固定开销   |

**建议的首轮判据**　下列样本数和阈值是实验设计，开始采样前固定，保留原始值供复审。

- 常规耗时和上传量每组预热一次。A/A 至少 3 对，候选至少 5 对。以 A/A 的最大绝对相对差作为该指标的
  本机波动参考。每对改善率为 `(A − B) / A`。至少 80% 的配对同方向且改善率中位数超过波动，
  才把差异计为收益。基线为零的指标直接比较绝对值。结果不稳定时复测并报告范围。
- CPU 透明长等待另做同配置、同计时开关的 20 对确认，预先把 `resolve ≥ 8 s`
  记作本机慢样本。8 秒位于历史普通样本和慢样本之间，仅用于此配置。
  长等待单独比较发生率和平均超时量 `sum(max(resolve − 8 s, 0)) / 运行次数`，
  两者均须下降，另报最大值和原始次数。这项不套用逐对同方向比例。
  若对照组未复现或证据不足，该项保持待验证。四次历史采样不能推导可靠的尾延迟。
- GPU 每个进程先算 P50/P95，再比较配对差异。帧时间包括 `wait_for_gpu`，
  不包含解析、初始建网格、PNG 回读和显示器扫描。另报准备时间，避免把每帧的成本转移到启动。
- 对照场景不能出现超出波动的退化。预算不得放宽，峰值 RAM、显存无可重复增长。
  输出不一致、缺页、错误语义变化或违反预算立即淘汰候选。只撤回本次实验的改动。

**检查点 B**　两份相同构建能重放相同画面，计时开关不影响输出，确认 GPU 实际执行、
有效预算一致。缺私有样本或硬件时只报告已覆盖的范围，保留相应验收项。

## 三、执行顺序

`B0` 完成后，CPU、Auto 和 GPU 可独立开发。性能采样在同一主机串行进行。
每个任务先用回归用例或诊断对照重现问题，再改一个变量，最后按上面的判据复测。
下文的渲染文件名相对于 [rasterizer](crates/render/src/rasterizer)，
GPU 文件名相对于其 [gpu 子目录](crates/render/src/rasterizer/gpu)。
定向检查编号见第五节。

### C1　定位透明合成的时间差

**依赖**　B0。**规模**　中。**涉及**　`stream.rs`、`spill.rs`、`crates/cli/tests/prepare_timing.rs`。

- 在 `BLOCKSCOPE_STREAM_TIMING` 下记录写线程收尾、预读线程启动与等待、桶绘制、桶数据释放、
  线程作用域退出及临时目录清理。用同一条主线程时间线核算，后台读写耗时独立记录。
- 每桶记录索引、字节数和耗时。4K 当前有 4096 个图块，每 4×4 个图块组成一桶，共 256 桶。
  将慢样本与普通样本逐段对比，避免把预读和绘制的重叠区间重复相加。
- **验收**　运行 T1。诊断关闭时 JSON 和 PNG 不变。列出慢样本的主要差额及剩余未计时区间。
  未复现时保留诊断结论，先推进 C3。

### C2　针对已确认的等待做一次有界实验

**依赖**　C1 定位到可重复的等待。**规模**　中。**涉及**　`stream.rs`、`spill.rs`、`stream/band.rs`、`crates/render/tests/render.rs`。

| C1 证据              | 首个实验                               | 必须验证                                             |
| -------------------- | -------------------------------------- | ---------------------------------------------------- |
| 线程创建或同步占主导 | 用一个常驻读取线程，最多预读下一桶     | FIFO、错误传递、取消后退出，无额外在途桶             |
| 桶分配与释放占主导   | 在现有双缓冲预算内复用容量，超额即释放 | 大桶之后小场景不长期保留峰值，等深顺序不变           |
| 临时文件清理占主导   | 单独比较少量文件加分段索引的原型       | 有界索引、分带重复读取、失败清理，计时覆盖到进程退出 |

**验收**　运行 T1 和 20 对长等待确认。慢样本发生率与持续时间均下降，整体中位时间无可测退化。
默认预算、强制溢写和分带输出均通过。
不得靠把清理延后到计时区间外取得收益。

**检查点 C**　记录慢样本是否复现、主要耗时、保留或撤回理由。对照组证据不足时不宣布解决。

### C3　确认可以安全跳过多少采样

**依赖**　B0。**规模**　小。**涉及**　`tile.rs`、`stream.rs`。

按普通不透明、镂空、半透明、特殊实体绘制分组，局部统计进入深度测试、深度拒绝、
纹理或边缘拒绝、最终写入。抽样估算 8×8 子块能整体拒绝的样本占比和维护成本。
常规运行不在像素循环中增加共享原子操作。

**验收**　运行 T1。拒绝数与写入数能还原原始测试总数。分别报告稠密、稀疏、
近到远和远到近用例。如果成组剔除的收益上限不足以覆盖维护成本，跳过 C4。

### C4　验证保守的分层深度剔除

**依赖**　C3 显示有潜力。**规模**　中。**涉及**　`tile.rs`、`crates/render/src/depth.rs`、`crates/render/tests/render.rs`、`crates/render/tests/golden_textures.rs`。

先只对普通不透明路径试验。沿用原扫描线得到的精确覆盖区间，在 64×64 图块内尝试
8×8 子块。仅当子块已经完全覆盖，且新片段的保守最近深度严格远于已存最远深度时跳过。
对已确认覆盖而跳过的样本按原语义累计 `pixelsTested`。不能证明安全时回到逐像素路径。
平面打包的 Z 分量不能直接用作顶点深度。保留精确平面求交、等深顺序和特殊通道。

**验收**　运行 T1 和 B0。覆盖孔洞、共面、负坐标、远原点、跨图块、斜面和分带边界。
图块局部提速须反映到 4K 进程中位耗时。与 C2 合并前分别记录单项结果。

**检查点 D**　对比关闭剔除和开启剔除的输出、统计、峰值与端到端耗时，复核有无重排绘制。

### A1　单独验证冷启动 Auto 的适配器探测

**依赖**　B0。**规模**　中。**涉及**　`policy.rs`、`crates/cli/src/commands/render.rs`、`crates/cli/tests/cli.rs`。

先保留页采样。只在现有策略已经确定选 CPU 的冷启动单图、解析后线程数至少为 8 的场合，
验证能否避开适配器探测。集中维护这条判断，保留需要完整诊断原因的调用路径。
通过测试计数器验证未调用探测函数。显式 CPU、GPU、DDA、热会话、多视图和 `cost` 策略保持原行为。

**验收**　运行 T2。覆盖 7/8 线程边界、0 线程自动解析、无 GPU 构建和 GPU 已初始化场景。
分别比较 A/B 两版 Auto，并用显式 CPU 作参照。独立报告选择耗时和进程耗时。

### A2　评估是否可以省略估算用的 32 页采样

**依赖**　A1 完成对照。**规模**　中。**涉及**　`crates/cli/src/runtime.rs`、`crates/cli/src/commands/render.rs`、`crates/cli/src/serve/streaming.rs`、`crates/mesh/src/builder/count.rs`、`crates/cli/tests/cli.rs`。

提交 `0c07329` 恢复了 Auto 预检。`estimate_mesh_quads` 还会构建场景索引、校验页面位置并尝试构页。
先建立失败用例，确认限额、非法位置和构页错误仍在分配大像素缓冲前返回，现有目标文件保持不变。
无法证明等价时保留原采样。服务端仅做兼容性回归，避免把单次 CLI 的结论套到长驻会话。

**验收**　运行 T2。错误码、后端和图像均与基线相同。独立给出节省的时间及保留的预检成本。

**检查点 A**　逐项决定探测和采样是否可以省略。Auto 收益不计入显式 CPU 的 4K 成绩。

### G1　逐帧核对上传字节和重复传输

**依赖**　B0。**规模**　中。**涉及**　`residency_stream.rs`、`residency_frame.rs`、`crates/cli/examples/residency_profile.rs`、`crates/render/tests/gpu_residency_translucent.rs`。

- 在面组可见性过滤后和实际写入处统计，按流式绘制或缓存晋升、紧凑或完整记录、
  不透明或半透明分组。现有 `uploadBytes` 等于流式几何字节加缓存上传字节。
- 单列对齐后的页原点表、额外索引和候选引入的其他主机上传。逐帧求和后再算分位数。
  设备内部搬移、GPU 解包读写和等待独立记录。不能用分段抽样值替代全量上传。
- 以同一会话内的页面、层、记录格式、面组及实际记录范围对比相邻帧。
  统计重复上传的字节、淘汰后重载次数和时间间隔。诊断只保留有界历史，避免复制整份几何。

**验收**　运行 T3。新分类合计可逐帧对齐旧统计，新增开销另列。现有示例测量连续旋转，
固定相机与转回原视角另加诊断用例，保持默认轨迹不变。`vss` 稳定后应当零几何上传，
否则先复查预算与缓存状态。

### G2　筛选无损记录布局

**依赖**　G1。**规模**　中。**涉及**　`record_compress_probe.rs`、`unpack_probe.rs`、`residency_encode.rs`、`instance.rs`。

| 原记录                  | 探针中的候选大小 | 进入真实帧实验的条件                                                 |
| ----------------------- | ---------------: | -------------------------------------------------------------------- |
| 32 B 紧凑记录           |             20 B | 每个字段可逆，检查 UV、AO、颜色、纹理和范围边界                      |
| 92 B 完整记录，网格对齐 |             52 B | 整个四边形的 12 个坐标均能无损往返到 1/16 网格，其他字段也能逐位还原 |
| 92 B 完整记录，非网格   |             76 B | 保留 f32 位置，恢复页偏移、透明度、标志和全部着色字段                |

运行 T4。现有探针按合成数据对照 Rust 解包结果，部分字段使用固定值。
必须另测真实记录的逐位往返，不能把单坐标的近似对齐率当作整条记录的合格率。
按 G1 实际流量加权，计入标记、页表、对齐、回退和解包开销。如果完整记录占主导，
优先比较将重复的 12 B `page_offset` 移到按页共享的表中这一项。

**验收**　给出每种格式可覆盖的真实字节比例和净节省估计。任何不能无损表示的记录沿用原格式。
选至多一种候选进入 G3，收益不足时直接转 G4。

**检查点 G**　审阅字节核算、硬件限制与往返测试。不得从理论压缩率推断帧率提升。

### G3　用完整帧验证最佳传输格式

**依赖**　G2 筛出可行候选。**规模**　中。**涉及**　`residency_encode.rs`、`residency_stream.rs`、专用布局或解包模块、对应 WGSL、`crates/render/tests/gpu_residency_translucent.rs`。

先限定在分页溢出的单一记录类型。尽量在 RAM 几何准备时完成编码，避免每帧重打包。
保留原布局回退，离线渲染继续使用现有 `GpuQuad`。检查设备绑定大小、工作组上限、批次分割、
跨页偏移、绘制顺序和缓冲区生命周期。若必须新增缓冲区，纳入原预算再做准入。

**验收**　运行 T3 和 B0。比较实际总上传量、额外绑定与绘制次数、完整帧 P50/P95、
预处理耗时及峰值。减小字节却没有端到端收益的实现撤回。

### G4　让连续帧复用高频页面

**依赖**　G1 检出可避免的重复传输。**规模**　中。**涉及**　`residency.rs`、`residency_ram.rs`、`residency_select.rs`、`crates/render/tests/gpu.rs`。

从原基线独立实验。按 G1 结果只试一种变化，例如在现有预算内优先保留反复被淘汰后立即重载的页。
历史信息只调整晋升或淘汰顺序，每帧仍依据当前相机判定可见性，未驻留的可见几何必须流式补齐。
覆盖快速反转、突然跳转、长期静止和预算不足时的行为。

**验收**　运行 T3 和 B0。重载字节减少且帧时间改善，静止和回访不产生持续抖动。
若 G3、G4 各自有效，再分别比较 A、仅 G3、仅 G4 和组合版本，防止重复计算收益。

**检查点 H**　`000001` 每帧零缺页，多角度画面一致，`vss` 无可测退化。
复核实际传输、峰值与完整帧分位数。准备阶段与交互阶段分别报告。

## 四、可复现的基准入口

以下命令在仓库根目录的 PowerShell 中执行。使用新的会话，先检查已有环境变量。
计时基线应取消设置所有影响本轮的 `BLOCKSCOPE_*` 诊断和调参变量，
包括 `BLOCKSCOPE_PROFILE_SWEEP`、`BLOCKSCOPE_RESIDENCY_SEGMENTS` 和 `BLOCKSCOPE_DIRECT_DRAWS`。
部分开关按变量是否存在生效，设为 `0` 仍可能开启。每个变体独立构建并保存哈希，
每个样本使用新的输出目录。下面展示一组样本，正式测量按 B0 轮换。

```powershell
Get-ChildItem Env: | Where-Object Name -Like 'BLOCKSCOPE_*'
git rev-parse HEAD
rustc -Vv
cargo build --locked --release -p blockscope-cli --features gpu --bin blockscope --example residency_profile
if ($LASTEXITCODE -ne 0) { throw '构建失败' }

$scene = (Resolve-Path -LiteralPath 'fixtures/private/000001.litematic').Path
$control = (Resolve-Path -LiteralPath 'fixtures/private/test-No2/vss.litematic').Path
$jar = (Resolve-Path -LiteralPath 'fixtures/private/texture/26.2-Fabric.jar').Path
$cli = (Resolve-Path -LiteralPath 'target/release/blockscope.exe').Path
$residencyExe = (Resolve-Path -LiteralPath 'target/release/examples/residency_profile.exe').Path
$run = New-Item -ItemType Directory -Path ('out/perf-' + [guid]::NewGuid().ToString('N'))
Get-FileHash -LiteralPath $cli, $residencyExe, $scene, $control, $jar
```

### CPU 单图

`--force-limits` 仅为复现已知本地压力样本。限额与错误用例须保留正常限制。
正式统计在进程外采集墙钟时间，`--json` 输出用于核对后端、统计和内容报告。

```powershell
$png = Join-Path $run.FullName 'cpu.png'
$stats = Join-Path $run.FullName 'cpu.json'
$log = Join-Path $run.FullName 'cpu.log'
$timer = [System.Diagnostics.Stopwatch]::StartNew()
& $cli render $scene --output $png --width 4096 --height 4096 --supersample 1 --threads 12 --backend cpu --stream-mesh on --texture-filter nearest --client-jar $jar --force-limits --color never --json 1> $stats 2> $log
$timer.Stop()
if ($LASTEXITCODE -ne 0) { throw "渲染失败，请检查 $log" }
$timer.Elapsed.TotalSeconds
Get-FileHash -LiteralPath $png
```

归因组单独设置 `$env:BLOCKSCOPE_STREAM_TIMING = '1'`。强制溢写对照仅对小样本设置
`$env:BLOCKSCOPE_TRANSLUCENT_BUDGET = '1'`。Auto 对照把宽高换成 384，
分别用 `--backend auto --auto-policy existing` 和 `--backend cpu`，每次新进程。

### GPU 完整帧

```powershell
& $residencyExe $scene $jar 60 0 1> (Join-Path $run.FullName 'dense.json') 2> (Join-Path $run.FullName 'dense.log')
if ($LASTEXITCODE -ne 0) { throw '000001 分页基准失败' }
& $residencyExe $control $jar 120 0 1> (Join-Path $run.FullName 'vss.json') 2> (Join-Path $run.FullName 'vss.log')
if ($LASTEXITCODE -ne 0) { throw 'vss 对照失败' }
```

[现有示例](crates/cli/examples/residency_profile.rs) 采用 45° 起始偏航、每步 2°、
24 步循环。它会忽略方块实体 NBT，不能代表实体完整场景。`timing=0` 用于正式成绩。
将最后一个参数换为 `1` 单独采集 GPU 诊断，检查 `gpuTimeSource`。
GPU 时间戳区间可能包含排队和同步。`resident`、`wanted` 和 `quads` 是末帧值。

截图另跑。参数顺序为 `场景 JAR 样本数 timing 预算MiB PNG路径`，预算必须为数字，
并核对两版 `budgetBytes` 一致。一次只导出末帧，多视角用固定相机测试或另跑多个终点。

## 五、回归与验收

### T1　图片、溢写与分带

```powershell
cargo test --locked -p blockscope-render --lib --test render --test golden_png --test golden_textures --test band_render --test band_memory --test band_png
cargo test --locked -p blockscope-cli --test prepare_timing --test band_output --test base_bounds --test portal_streaming --test auto_cost
```

### T2　选路与兼容性

```powershell
cargo test --locked -p blockscope-render --features gpu --lib rasterizer::policy
cargo test --locked -p blockscope-cli --features gpu --bin blockscope --test cli --test auto_cost --test serve
```

先跑 T1 的无 GPU 构建，`portal_streaming` 仅在那里启用。`auto_cost` 只覆盖可选策略，
A1、A2 还需为默认策略补充用例。

### T3　真实 GPU 回归

```powershell
cargo test --locked -p blockscope-render --features gpu --test gpu_residency_translucent -- --nocapture
cargo test --locked -p blockscope-render --features gpu --test gpu gpu_page_residency -- --nocapture
```

核对实际执行用例数与日志。出现 `skipping` 或 `BackendUnavailable` 时注明未覆盖。
至少比较四个视角，覆盖玻璃、冰、水、非网格模型、负坐标、跨批传输和缓存切换。
逐像素对比使用相同平台、相同后端的基线。

### T4　记录分布和解包探针

沿用第四节解析出的绝对路径。Cargo 测试进程以所属 crate 目录为工作目录。

```powershell
$env:BLOCKSCOPE_COMPRESS_LITEMATIC = $scene
$env:BLOCKSCOPE_COMPRESS_JAR = $jar
cargo test --locked --release -p blockscope-render --features gpu --lib record_compress_probe -- --ignored --nocapture --test-threads=1
cargo test --locked --release -p blockscope-render --features gpu --lib unpack_probe -- --ignored --nocapture --test-threads=1
```

确认日志包含实际分布、每种布局的 `verified=true` 和计时。缺少时间戳支持时只能报告已验证的部分。

### V1　联合复测与交付

**依赖**　检查点 A、C、D、G、H 均有结论。**规模**　中。**涉及**　`tasks/todo.md`、
`docs/performance.md`、`docs/zh/performance.md`、`docs/residency-framerate-results.md`。

1. 只合并通过独立验证的改动，冻结最终构建并用原始基线重跑 B0。检查每条路径的验收指标，
   对每个仍未复现的异常、未覆盖的硬件或未通过的目标单独标注。
2. 运行以下检查，记录失败和跳过项。人工逐项复核相同视角的图片和 3D 截图，
   特别检查透明交叠、镂空边缘、远坐标接缝以及相机反转时的缺面或闪烁。
3. 更新双语图片性能记录、分页实验记录和任务状态。仅提交可公开的汇总与可复现命令，
   私有投影、客户端资源、原始日志与渲染图留在本地。未达到共同目标时保持 GOAL 未完成。

```powershell
cargo fmt --all --check
cargo build --locked --workspace
cargo xtask check
cargo clippy --locked --workspace --all-targets --features blockscope-cli/gpu,blockscope-cli/diagnostics -- -D warnings
cargo test --locked --workspace --features blockscope-cli/gpu,blockscope-cli/diagnostics
```

**每项实验都填写一行**，对照和候选写明样本数、单位及范围，失败实验同样保留。

| 实验与场景         | A / B 构建         | 主指标与波动         | RAM / 显存峰值 | 输出与测试                   | 结论与理由         |
| ------------------ | ------------------ | -------------------- | -------------- | ---------------------------- | ------------------ |
| 任务编号、单一变量 | 提交号、二进制哈希 | 基线、候选、配对差异 | 预算及实测     | 哈希或差异数、缺页、人工检查 | 保留、撤回或待验证 |

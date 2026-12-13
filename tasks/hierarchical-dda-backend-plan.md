# 分层 DDA 后端实施计划 V1

**状态**　V1 已实现，合成对照见[性能记录](../docs/performance.md#hierarchical-dda)。私有故宫场景未验证。

代码基线为 `2519f09`。分带输出在 `ea29640` 完成独立验收，之后才开始 DDA 开发。

[DDA 规格](hierarchical-dda-backend-spec.md) · [前置分带计划](row-band-output-plan.md) · [执行清单](todo.md#分带输出与分层-dda-v1)

## 前置条件与交付顺序

本计划接在 **RB10 分带独立验收通过** 之后。DDA 复用带区间、行接收、PNG 与文件提交约定。
网格光栅化、图元暂存和透明桶只属于原 CPU 路径。生产 DDA 从场景和材质快照出发，按射线求交。
仅离线 `render --backend dda` 可选择该模式，`auto`、GPU、其他子命令与服务协议保持原行为。

| 检查点 | 任务 | 通过证据 |
| --- | --- | --- |
| A　参考与准入 | D1、D2、D3 | 独立参考能发现错误。非法输入和预算超限在产生输出前失败 |
| B　场景与表面 | D4 → D5 → D6 | 逐格状态和逐面属性与现有未合并网格一致，包含液体与跨页邻居 |
| C　逐格求交 | D7、D8 → D9 | 负坐标、格面、棱角、越界模型都能返回正确的面和深度 |
| D　合成与加速 | D10 → D11 → D12 | 逐格和分层遍历命中一致，带高与线程数变化不改变 PNG |
| E　用户入口与验收 | D13、D14 | CLI 选择、拒绝、统计和三组图像对照均有证据 |
| F　测量与结论 | D15 → D16 | 有可复查的正确性、时间和内存记录。私有场景缺失时注明未验证 |

按表中顺序交付。RB10 后 D1、D2、D3 的用例可分别准备，共用模块的导出与 CLI 接线依次合并。
D8 的相机与边界测试可和 D7 的越界索引并行。D13 与 D14 在 D12 的返回值和测试观测
接口固定后可以并行。网格公共语义的提取依次完成。
`R/`、`M/`、`C/` 分别代表 `crates/render/`、`crates/mesh/`、`crates/cli/`。
范围 S 涉及 1 至 2 个文件，M 涉及 3 至 5 个。新增测试目标随对应任务创建，
每项先用具体反例验证测试能失败，再完成实现。每次运行都要检查实际命中的用例数。

## 模块边界

- **CLI** 在 [render 命令](../crates/cli/src/commands/render.rs) 内识别实验选项、检查内容、
  准备资源、传递预算并提交临时文件。沿用已有解析与材质诊断。DDA 统计只在此模式序列化。
- **mesh** 提供只读的方块状态、邻域与表面访问能力，负责现有模型、遮挡、顶点 AO、
  流体与 UV 的一致性。通过受限的访问函数提供数据，保持 `PageGrid` 和 `PaletteTables` 内部可见。
  不引入对 render 的依赖。
- **render** 在独立的 `dda` 模块中持有稀疏索引、射线遍历和合成逻辑。
  每次调用只有一个活动带，各工作线程只保留当前射线的候选与命中。
  内部测试可关闭跳空或记录样本轨迹，这些选项不加入 CLI 或服务协议。
- **测试** 用完整网格做小场景参考，单独保存命中身份和顺序。生产路径不调用整场建模、
  光栅化或按全世界包围盒分配的[诊断网格](../crates/render/src/visibility/grid.rs)。

## A　参考与准入

### D1 建立独立的小场景参考

**依赖**　RB10。**范围**　M，`R/src/lib.rs`、`R/src/dda/mod.rs`、
`R/src/dda/tests/mod.rs`、`R/src/dda/tests/reference.rs`、`R/src/dda/tests/scenes.rs`。

在测试构建中用 [build_mesh_with_options](../crates/mesh/src/builder.rs) 关闭合并、量化和
结构化实例。直接枚举解包后的页和面，用独立的 f64 射线与三角形求交，逐样本从远到近
执行 source-over。保留页原点、页内面序号、三角形、深度、颜色及终止面。参考只共享输入、
相机和已解析资源，不调用生产遍历、求交、排序或混合函数。

**验证**　`cargo test --locked -p blockscope-render --lib dda::tests::reference`。
单立方体、空场景、前后两面与手算色值通过。给比较器送入缺面、错序和错 UV 的结果必须被拒绝。

### D2 先判定能否使用 DDA

**依赖**　RB10。**范围**　M，`C/src/commands/render.rs`、`C/src/commands/render/dda.rs`、
`C/src/commands/render/dda/admission.rs`、`C/src/commands/render/dda/tests.rs`。

把参数校验和场景检查分开。先在 CLI 局部区分实验选项与原有 `RenderBackend::parse`，
复用 RB1 的带高校验，默认 B = min(64,H)。按规格拒绝冲突组合。解码后遍历全部保留记录，
按 entity、sign_text、block_entity 的全局优先级及各自的稳定序号选择原因。再核对材质快照和
模型引用，保留解析器选定的替代模型。检查通过后才允许建索引和打开临时输出。到 D13 再公开入口。

**验证**　`cargo test --locked -p blockscope-cli --bin blockscope dda`。
一组用例覆盖混合类别与反向排列区域、告示牌两面、仅 Text2 至 Text4、空文字、
未知方块实体、异常模型、丢弃和重复记录。显式跳过 NBT 仍要拒绝保留的普通实体，
沿用截断恢复语义并提示可能省略后续内容。

### D3 建立可注入的内存与页数预算

**依赖**　RB10。**范围**　M，`R/src/dda/mod.rs`、`R/src/dda/budget.rs`、
`R/src/dda/tests/budget.rs`、`C/src/commands/render/dda.rs`。

CLI 正常模式取一次 `mesh_limits(false)`，以检查过的 `400 × max_quads` 字节和
`max_pages` 约束 DDA。强制模式把两项表示为无限制，不乘以 `usize::MAX`。
按容量预先申请额度，再做可失败分配，核对实际容量，释放时归还。扩容要覆盖新旧分配同时存活的峰值。
索引、构建暂存和所有线程的工作内存共享总额。`indexBytes` 只报索引容量峰值，
另记合计峰值。场景、材质、像素和编码器沿用各自的限制与计量。

**验证**　`cargo test --locked -p blockscope-render --lib dda`。用刚好足够和少一字节的
预算验证并发预留、扩容和错误回收。验证 `MESH_LIMIT_EXCEEDED`、`PAGE_LIMIT_EXCEEDED`、
`COORDINATE_OVERFLOW` 的映射。强制模式仍须拒绝真实算术溢出、无法分配和非法尺寸。
检查点 A 要求参考、内容和资源三类失败可区分。

## B　场景与表面

### D4 按区段解析重叠区域

**依赖**　D1、D3。**范围**　M，`M/src/view.rs`、`M/src/lib.rs`、`R/src/dda/mod.rs`、
`R/src/dda/index.rs`、`R/src/dda/tests/index.rs`。

在 mesh 复用已有的占用页判定和区域调色板查找，提供可提前中止的候选页枚举。
按受预算管理的有序页键去重，逐页解析所有覆盖区域，包含全空气的后写区域。
保留胜出的区域和状态身份。以欧几里得除法定位 16³ 区段，使用局部调色板、
4096 个可寻址位置与 64 位子块占用掩码。每一位对应 4³ 格。空区段释放临时存储。
构建期间的候选集合与重叠区域列表也计入 D3，不预先创建未计量的整场索引副本。

**验证**　`cargo test --locked -p blockscope-mesh --test view` 和
`cargo test --locked -p blockscope-render --lib dda::tests::index`。以
[`SceneBlockView::resolve`](../crates/mesh/src/view.rs) 为对照，核验非零空气编号、
负坐标、后写空气、超过 255 种局部状态和远隔的两个小区域。内存不得按两区域之间的空体积增长。

### D5 共享方块表面规则

**依赖**　D4。**范围**　M，`M/src/builder.rs`、`M/src/builder/surface.rs`、
`M/src/page.rs`、`M/src/lib.rs`、`M/tests/surface.rs`。

从原建模代码提取只读邻域查询和单格表面访问函数。原页网格与稀疏索引都能提供相邻状态、
遮挡和规范状态身份。复用邻面剔除、逐顶点 AO、面法线、色调、着色开关、层与 Q12 UV。
保持页局部 f32 运算和原坐标精度。按需发射单格面，禁止为每条射线分配完整页。
每个候选保留可排序的源身份，顺序与未合并网格一致。

**验证**　`cargo test --locked -p blockscope-mesh --test surface --test builder --test catalog`。
比较逐面属性与顺序，覆盖同状态贴面、部分遮挡、旋转模型、跨区段 AO 及镂空。
对照既有 CPU 颜色和纹理 golden，防止共享逻辑提取改变光栅结果。

### D6 复用流体与含水方块几何

**依赖**　D5。**范围**　M，`M/src/builder/fluid.rs`、`M/src/builder/surface.rs`、
`M/tests/surface.rs`、`R/src/dda/index.rs`、`R/src/dda/tests/surfaces.rs`。

将原流体发射器与页存储解耦，用同一邻域计算角高、邻面隐藏和水层，保持先流体再模型的次序。
在小场景测试中按页、区域、格子 y/z/x 和发射次序展开全部候选，逐面与 D1 的网格对齐，
核对数量和属性后建立源身份到页内面序号的映射。映射仅供测试使用。

**验证**　运行 D5 的测试和 `cargo test --locked -p blockscope-render --lib dda`。
必须覆盖斜水面、上覆同类流体、跨区段水体、含水台阶和空邻居。检查点 B 要求逐面一致，
并通过 `cargo test --locked -p blockscope-render --test golden_png --test golden_textures`。

## C　逐格求交

### D7 索引越界表面

**依赖**　D4 至 D6。**范围**　M，`R/src/dda/index.rs`、`R/src/dda/overhang.rs`、
`R/src/dda/tests/overhang.rs`、`M/src/builder/surface.rs`。

按模型预计算局部保守范围，普通格内模型不建附加引用。对真正伸出单元的表面，
把源格和面标识登记到覆盖的外部格，更新相应区段、子块掩码和射线搜索范围。
允许只有外部引用的空区段。保留原始 `Scene.bounds` 供相机取景。
先校验跨度及引用数量，逐批受预算约束地分配，避免一个异常模型引发无界展开。
完全位于格内且只接触格面的模型无须向外复制，边界接触由 D8 处理。

**验证**　`cargo test --locked -p blockscope-render --lib dda`。直接查询只有越界部分的格子，
覆盖同区段、跨区段和场景外侧。多格引用必须指向同一个源面。检查取景参数不变、
异常跨度有明确错误、页数与引用容量受 D3 控制。

### D8 从全图采样中心生成射线并逐格行走

**依赖**　D1、D4。**范围**　M，`R/src/dda/mod.rs`、`R/src/dda/ray.rs`、
`R/src/dda/walk.rs`、`R/src/dda/tests/walk.rs`。

使用 [Camera](../crates/render/src/camera.rs) 公开的 center、right、up、scale、forward。
全图内部尺寸记为 Wi、Hi。成像平面上的点为
`center + right × (x+0.5−Wi/2)/scale + up × (Hi/2−y−0.5)/scale`。
沿 forward 与搜索盒求有符号的进入和离开深度。成像平面穿过场景，不能把负深度截为零。

先实现每格步进的可验证版本。零方向轴用平行区间测试，贴面或贴棱时全程访问两侧或四侧。
跨多轴边界时先枚举接触单元，再推进全部并列轴。按格面坐标重算深度，处理有符号零和
反向进入。每轮要么推进格坐标，要么退出。空场景和未命中直接返回背景。

**验证**　`cargo test --locked -p blockscope-render --lib dda`。把射线上的点投回原像素中心，
与独立的逐盒相交结果核对访问集合及顺序。包括正负向、负坐标、进入点恰在边界、
穿棱角、方向接近零、极小场景、球形取景和非方形画幅。

### D9 命中真实模型并采样

**依赖**　D6、D7、D8。**范围**　M，`R/src/dda/mod.rs`、`R/src/dda/intersect.rs`、
`R/src/dda/shade.rs`、`R/src/dda/tests/hits.rs`、`R/src/dda/index.rs`。

按 D5 的稳定身份查询源面，单条射线遇到重复引用时只计算一次。首次看到源面时对整条有效
射线区间求交，不能因交点位于稍后格子就永久排除。按保存法线剔背面，
以 f64 投影三角形的边函数和重心坐标确定正交射线的交点及深度。沿用
`abs(edge) < 1e-12` 的退化判定与闭边规则。共享对角线只接受一次，保留来自不同面的等深命中。

复用面光照、AO、Q12 解码和 [TextureSet 采样](../crates/material/src/texture.rs)。
按 CPU 的运算顺序得到直通 RGBA，纹理乘入后才判断 cutout。去重及命中列表属于每线程工作区，
每条射线结束后复用。源面身份不能用深度或材质替代。

**验证**　`cargo test --locked -p blockscope-render --lib dda`。
逐样本核对 D1 的面、深度、UV、颜色与 cutout 判定，覆盖 flat-v1/simple-ao-v1、nearest/linear、
薄面、楼梯、流体和跨格引用。检查点 C 要求无漏面、重复命中或卡在边界的射线。

## D　合成与加速

### D10 按真实交点合成透明层

**依赖**　D9。**范围**　M，`R/src/dda/mod.rs`、`R/src/dda/composite.rs`、
`R/src/dda/tests/composite.rs`。

在有效命中中选最近的 opaque 或通过阈值的 cutout，等深取提交序号最小者。
只保留严格更近的透明命中，按深度升序、等深提交序号降序处理。使用预乘累计颜色、
alpha 和剩余透射率，最后加入一次终止面或背景并恢复直通颜色。
先完成逐格基线，提前停止只在能证明没有更近或同深度待处理命中时启用，不用近似透明阈值。

**验证**　`cargo test --locked -p blockscope-render --lib dda`。验证规格手算的
`(170,0,85,191)`、`(85,0,170,191)`、`(128,128,0,255)`，以及 0、0.5 两侧、
恰好 0.5、alpha 为 1、同深度透明与终止面、透明背景和高密度透明层。与 D1 反向合成对照。

### D11 增加区段和子块两级跳空

**依赖**　D7、D10。**范围**　M，`R/src/dda/walk.rs`、`R/src/dda/index.rs`、
`R/src/dda/tests/skip.rs`。

遍历按 16 格区段、4 格子块、单格三级推进。只有当前区间完全没有普通格或越界面候选时
才允许跳到出口，沿面行走时所有并行接触的候选区域都要为空。复用 D8 的并列轴处理。
测试保留关闭两级跳空的路径。全图记录完整跳过的空区段数和实际检查格数，子块跳过次数
仅用于测试及诊断。

**验证**　`cargo test --locked -p blockscope-render --lib dda`。两个专用场景分别只触发
区段与子块跳空，验证访问格数减少。再用固定种子的稀疏场景、跨界引用、负坐标及格面射线
逐样本比较开启前后的命中序列、终止面与颜色。未命中、零长接触不能虚增跳过计数。

### D12 交付分带图像和独立统计

**依赖**　D10、D11，复用 RB1、RB2、RB4。**范围**　M，`R/src/lib.rs`、
`R/src/dda/mod.rs`、`R/src/dda/render.rs`、`R/src/band.rs`、`R/src/dda/tests/render.rs`。

单次准备索引，按带内互不重叠的行切分任务。每个样本使用绝对行号，线程内完成求交与合成。
复用 RB4 的量化及 alpha 加权降采样，把共用入口放在 render 的中立模块，
避免 DDA 引用光栅 tile、投影表和溢写器。按带同步提交并汇总线程计数。
首个错误终止后续提交，收齐工作线程，释放预算及临时对象。

**验证**　`cargo test --locked -p blockscope-render --lib dda`，并重跑 RB9 的三个渲染测试目标。
B = 1、7、H，线程 1/4，S = 1 至 4，开启和关闭跳空时 RGBA8 和 PNG 字节完全相同。
射线总数恰为 `W × H × S²`。检查点 D 还要求 B = H 无额外整帧副本，活动像素不超过
`28WBS² + 4WB`，密集命中超预算与接收方中断时可清理。

## E　用户入口与验收

### D13 接通显式 CLI 路径

**依赖**　D2、D3、D12、RB3。**范围**　M，`C/src/commands/render.rs`、
`C/src/commands/render/dda.rs`、`C/src/commands/render/output.rs`、`C/tests/dda.rs`、`C/tests/signs.rs`。

在 CPU、GPU、自动估算及网格准备之前分发显式 DDA。复用原场景解析器和颜色或材质快照，
按 D2 做内容准入，用 D3 的限额调用 D12。复用 RB3 的提交和失败清理。
仅成功后输出实验标识或规格要求的独立 JSON。保留 `--ignore-block-entity-nbt` 的明确警告与布尔标记。
未选择 DDA 的调用不做 DDA 预检，不修改共享枚举或服务端后端解析。

**验证**　`cargo test --locked -p blockscope-cli --test dda --test cli --test signs --test serve`。
逐一核对参数冲突、默认带高、单角度、普通方块与无记录的告示牌、拒绝矩阵及原文件保护。
`DDA_UNSUPPORTED_CONTENT` 须含原因和位置，提示 `--backend cpu --stream-mesh off`，
退出 2，无成功 JSON。显式跳过 NBT 也不得放行已解码的普通实体。以配置好字体的
仅 Text2 用例实测回退。核对人类可读输出和 JSON 的十个必需字段、计数与有效后端。

### D14 区分真实成像差异和实现缺陷

**依赖**　D1、D9 至 D12。**范围**　M，`R/src/dda/tests/mod.rs`、
`R/src/dda/tests/parity.rs`、`R/src/dda/tests/scenes.rs`、
`R/src/rasterizer/project.rs`、`R/src/rasterizer/tile.rs`。

仅在测试构建中捕获指定内部样本的 CPU 投影与混合轨迹。先从 CPU 和 D1 独立生成例外集合，
锁定后再比较 DDA。每个例外记录坐标、面身份、受影响样本和单因素重放结果。
用三组固定反例分别证明平均深度次序、透明四边形共享对角线双重混合、透明投影坐标与深度
往返 f32 的影响。若某层次出现差异，其他层次的阈值保持不变。

| 对照 | 通过条件 |
| --- | --- |
| DDA 与独立参考 | 逐样本有效命中和终止面一致，最终 RGBA8 各通道最大绝对差 ≤ 1，非零 alpha 覆盖差为 0，无例外 |
| DDA 与原 CPU exact | 普通像素满足相同的通道与覆盖阈值。只放宽已有证据的具体样本，其余样本仍比较 |
| DDA 自身不同带高、线程及跳空配置 | 解码 RGBA8 和 PNG 字节全部相同 |
| CPU 分带与原 CPU | RB10 全部要求持续成立 |

**验证**　`cargo test --locked -p blockscope-render --lib dda::tests::parity`。
逐图保存未筛选差异数、占比、各通道最大差与坐标、覆盖差、三类例外数量和去重并集。
加入故意漏面、交换顺序、错 UV 和错误遮挡的负例，确保比较器会失败。
检查点 E 拒绝整片透明区域豁免和任何未解释的超差。三种例外按内部样本统计，
同时报告受影响输出像素的去重并集，保留同像素中未获豁免样本的比较结果。

## F　测量与结论

### D15 做可重复的三路径对照

**依赖**　D13、D14。**范围**　M，`C/Cargo.toml`、`C/examples/dda_compare.rs`、
`C/src/commands/render.rs`、`C/src/commands/render/band.rs`、
`C/src/commands/render/dda.rs`。

通过同一个 release 二进制的独立子进程，比较原 CPU exact、CPU 分带、DDA。
为示例声明 `required-features = ["diagnostics"]`，分阶段计时走独立诊断输出，保留用户 JSON 结构。
每轮使用独立输出目录，记录输入和资源标识、全部参数、提交、构建选项、机器和原始数据。
以父进程记录的启动至成功退出时间为端到端耗时，单列文件提交完成时间。
有效输出吞吐量为 `W × H / 端到端秒数`。另报解析、材质、准备、执行、编码与重放开销，
对并行重叠的阶段不做简单相加。记录像素/秒、峰值驻留内存、索引与临时文件字节。
Windows 记录子进程的峰值工作集，Linux 记录峰值 RSS，并注明平台与单位。
无法获取的指标明确标为缺失。对照脚本不得把拒绝、缺图或老文件计作成功。

**验证**　先以可重复生成的稀疏、密集、透明和额外内容四个合成输入运行
`cargo build --locked --release -p blockscope-cli --features diagnostics --bin blockscope --example dda_compare`
产生的程序。约定示例入口为
`target/release/examples/dda_compare --bin target/release/blockscope --synthetic`。
验证同一输入的三份参数除输出路径、后端及分带选项外一致，CPU 两份文件相同。
被拒绝的运行只记录原因，不产生速度或图像指标。

### D16 记录实测范围与发布边界

**依赖**　D15。**范围**　M，`docs/rendering.md`、`docs/performance.md`、
`docs/user/cli.md`、`docs/zh/user/cli.md`、`tasks/todo.md`。

先记录合成场景。固定 D15 构建产物的哈希，整组复测不重新编译。具备私有输入时按
[故宫复测参数](hierarchical-dda-backend-spec.md#性能证据与范围)
在三条路径一致启用 `--force-limits`，固定同一个 jar、12 线程、nearest、S = 1、
1024² 和 2048²、分带 B = 64。每组一次预热，三次正式运行轮换首发路径，保留原始值和中位数。
核对大图原始差异并对差异坐标局部复查。完整场景被拒绝时保留拒绝证据。显式省略 NBT 的
对照只能另列，三方参数一致且不能替代完整场景。输入缺失时将故宫结果标为未验证。

**验证**　执行下列检查，核对帮助、文档、测量表与原始记录。分别给出 V1 功能是否符合规格、
完整故宫是否可比较、是否有稳定收益三项结论。缺少可比较的实测、存在未解释差异或超预算时，
不据此推进 GPU 或改动默认后端。V1 保持显式实验入口。

```sh
cargo test --locked -p blockscope-render --lib dda
cargo test --locked -p blockscope-render --test band_rows --test band_png --test band_render
cargo test --locked -p blockscope-render --test render --test golden_png --test golden_textures
cargo test --locked -p blockscope-mesh --test view --test surface --test builder --test catalog
cargo test --locked -p blockscope-cli --test dda --test band_output --test cli --test signs --test serve
cargo build --locked --workspace
cargo xtask check
git diff --exit-code -- fixtures/golden
```

## 风险与处置

| 风险 | 处理方式 |
| --- | --- |
| 共享表面函数带来相同缺陷 | D1 先保留独立参考和手算反例，D5、D6 复核旧 golden 与逐面属性 |
| 跨格面、贴边射线被跳空漏掉 | D7 登记外部候选，D8 保留逐格版本，D11 逐样本比较两个层级 |
| 高密度透明层或恶意跨度耗尽内存 | D3 将引用、暂存与全部线程一起计量。超限终止并清理，不裁掉远层 |
| CPU 透明混合差异掩盖错误 | D14 在查看 DDA 输出前固定例外，独立参考保留全部样本 |
| 私有输入不可用或包含实体 | D16 列明缺失或拒绝原因，保留可复现的合成结果，不推断故宫性能 |

V1 的内容和兼容性取舍已确定。实现中如需扩大内容范围、变更协议或降低一致性门槛，
先单独记录规格变更。停用实验路径只需使用既有后端，原渲染器和输出接口保持可用。

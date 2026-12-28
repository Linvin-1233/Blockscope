# 变更日志

[English](CHANGELOG.en.md)

本文件记录面向用户的变更。格式参考 [Keep a Changelog](https://keepachangelog.com/zh-CN/1.1.0/)，
版本号遵循 [Semantic Versioning](https://semver.org/lang/zh-CN/)。

## [Unreleased]

### 新增

- 单视角 PNG 支持 `--backend cpu --band-rows N` 逐带输出，另可显式选择实验性
  `--backend dda`。分层射线遍历保留擦边命中，并按暂存数据的实际生命周期核算内存。

- 新增 `cargo xtask entity-sync` 与定时/手动 CI 工作流：自动获取客户端 jar，
  枚举实体注册表与烘焙模型层，报告尚未登记的实体 ID，并生成可审阅的模型
  配置候选（始终 `reviewed: false`，不覆盖既有登记，不提交游戏资源）。
  `cargo xtask entity-gallery` 新增 `--witnesses`，为谓词无法自动合成的变体
  提供保存数据，使逐项 review 报告不再有 fail-closed 样本。
- 实体渲染读取更多保存状态（均对照 26.2 客户端字节码验证）：
  动物（狼愤怒毛色、项圈染色、狐狸睡眠毛色与 `Crouching` 姿态、绵羊羊毛
  调色与 26.2 羊毛底绒层、行商羊驼地毯）、怪物与杂项（雪傀儡南瓜默认方块
  状态、凋灵 `Invul` 缩放与无敌贴图、铁傀儡裂纹、劫掠兽攻击/眩晕/咆哮姿态）、
  人形（盔甲架 `Invisible`、沼骸 `sheared`、唤魔者与幻术师施法姿态、
  猪灵端详物品与上弦弩姿态、假人隐藏层与手臂姿态、`FallFlying` 头部俯仰）、
  以及隐形物品展示框（不绘制框体，物品外移 1/16）。
- `cargo xtask entity-fixture-audit` 现在识别由代码状态模块消费的 NBT 键
  （装备、盔甲、保存姿态），只把真正未消费的键报告为缺口。
- 新增 `cargo xtask entity-visual-report`：使用对应版本的本地 jar 渲染实体测试
  投影，生成五视角 HTML/JSON 验收报告；记录输入、资源和程序哈希、NBT/贴图
  审计，并支持前后候选的 RGBA 像素比较和差异图。报告不会自动批准视觉验收。
- 页面常驻会话新增可选 GPU 队列时间戳与 CPU 分阶段计时，以及完整画面性能探针
  `residency_profile`。计时默认关闭，保持窗口异步呈现。
- 页面常驻会话新增 GPU surface 呈现，在 GPU 上完成超采样缩小和窗口背景合成；
  图片捕获继续使用显式回读。新增可选的后台 RAM 几何准备，结果队列限制页数与
  字节数，支持取消和事件循环唤醒。本地调试窗口已接入，减少显示开销和输入线程工作。
- 解析 `.litematic` 的 `Entities` 列表到 Scene IR：支持 v1 wrapper 和 v2+
  直接格式，保留 id、位置、朝向、Motion 和原始 NBT；负尺寸 region 的位置
  归一化到最小角点；`inspect`、`stats` 和 manifest 报告真实实体数量，
  scene hash 覆盖实体数据。
- 新增 `blockscope-entity` 实体注册表和模型 DSL：版本化 JSON、NBT 变体谓词、
  精确部件模型、静态姿态、附件、7 种 model kind，以及
  `cargo xtask entity-coverage` 覆盖率门禁。
- 新增实体材质层：多贴图槽、per-texture tint、16 色 dye 表、painting motive、
  billboard，以及无 IO 的 `EntitySnapshot`。实体贴图缺失时已知实体回退中性灰，
  未知实体回退洋红。Litematica 保存时不包含玩家，因此玩家不在实体范围内。
- 新增 `blockscope-text` 文本层：`reference`/`space`/`bitmap`/`unihex` 字体、
  JSON 文本组件、legacy `§` 格式码、换行/对齐、阴影/粗体/斜体/下划线/
  删除线、背景，以及无 IO 的 `TextSnapshot`。
- 新增 `blockscope-item` 物品层：旧版 `tag`/新版 `components` 物品栈、
  `minecraft:item_model` 查找、1.20–1.21.3 `overrides`、1.21.4+ 模型树、
  generated/cuboid 几何、display 变换、物品 tint、special 描述符和无 IO 的
  `ItemSnapshot`。新增 `cargo xtask item-coverage` 覆盖率报告。
- 新增 `blockscope-entity-mesh` 实体网格层：parts box UV/姿态、block/item/
  painting/billboard/display/special 七种模型、物品/方块/文本附件、真实
  `text_display` 文本、相机 billboard、纹理合并、实体 page 合并和渲染包围盒。
  `render`、`mesh`、`animate`、`bench` 和 `serve` 已接入实体几何。
- 新增 humanoid 精确模型的第一批数据和本地反射审计工具：标准
  `humanoid_adult`/`skeleton_adult` family、26.1+ 僵尸接入、条件贴图
  selector（村民职业/类型/等级）和 `cargo xtask entity-model-dump`。该工具
  只使用本地 client jar 和库目录，不向仓库写入游戏代码或资产。
- 从 26.2 client jar 的 baked `ModelLayers` 补齐 humanoid 几何：僵尸/尸壳/
  溺尸/巨人、骷髅/流浪者/沼泽骷髅/焦骸/凋灵骷髅、村民/流浪商人/僵尸村民、
  灾厄村民/女巫、猪灵/猪灵蛮兵/僵尸猪灵，以及 wide/slim 假人模型。新增
  `cargo xtask entity-model-layer`，并修正 Y-up 转换中的部件旋转符号、baked
  root 缩放/偏移和僵尸手臂静态姿态；村民/僵尸村民的叠加贴图层略微外扩以
  避免共面深度冲突。村民和僵尸村民按 `VillagerData` 的类型、职业、等级选择
  贴图层；等级 0 的徽章槽保持可选。新增 `cargo xtask entity-model-audit`，
  将 baked layer 归一化后逐项比较内置 family；最初 50 个 family 通过原有检查，
  新增加的严格检查会明确拒绝尚未支持的 scale/UV 情况，不再将其算作验证通过。
- 新增动物和怪物精确模型：牛、猪、鸡（temperate/cold/warm 及 baby）、
  羊（剪毛、羊毛层、dye tint）、马（7 种毛色及 baby）、苦力怕（充能外层）、
  蜘蛛/洞穴蜘蛛（发光眼睛层）和末影人（发光眼睛层）。这些 family 均从
  26.2 baked `ModelLayers` 生成并纳入审计。
- 完成 26.2 非玩家实体清单：157/157 个唯一 ID、161 条版本记录、270 个变体、
  167 个 family。补齐剩余水生、陆生、小型动物、26.x 新生物、投射物、载具、
  载荷矿车和不可见实体模型，并为拴绳结接入真实几何和变体选择。
  这是 26.2 覆盖；旧目标版本和视觉验收仍未完成。
- 新增交互式 GPU 会话 `GpuFrameSession::new_interactive`（`blockscope-render`
  的 `gpu` feature）：不透明和裁切 quad 一次性编码为 32 字节紧凑记录，按
  256x64x256 区域和面朝向分组，绘制时做视锥和面组剔除，帧留在 GPU 上直到
  回读。每 pass 的 GPU 时间通过时间戳查询上报（`gpuOpaqueUs`、
  `gpuTranslucentUs`、`gpuFrameUs`、`gpuTimeSource`）。含公告牌的场景以
  `BILLBOARD_UNSUPPORTED` 拒绝，而不是渲染错误。
- 新增紧凑 WBOIT 半透明（`new_interactive_wboit`）：半透明 quad 以 32 字节
  记录存放在逐区域 arena 中并使用同样的剔除，半透明字节数比完整记录基线
  少 2.9 倍。
- 新增基于单一共享 arena 的页面常驻会话（`PageResidencySession`）：常驻页
  按槽位寻址，每帧两次顶点缓冲绑定，而不再是每页一次。
- 新增页级遮挡剔除：每页 6 位封闭面掩码，从相机出发广度优先遍历。它正确
  且便宜，但只有在页面而非区域成为绘制单位后才改变帧时间。
- 新增 `MeshBuildOptions::structured`：mesh builder 为每个渲染方块输出一条
  `BlockInstance`（位置、规范状态 id、可见模型 quad 索引、逐 quad AO、
  页 quad 范围），并暴露每个状态的 `StateGeometry`。quad 流不变。贪心合并
  与结构化输出不能同时开启（`INVALID_MESH_OPTIONS`）。

### 变更

- 流式不透明路径的深度带数从 12 改为 16，staging 积压等待阈值从 32 MiB 改为
  128 MiB。两个默认值都来自 2–24 带与 32/64/128 MiB 的扫描；`000001` 在 720p
  下的同一组三轮测试中，帧时间中位数从 189.9 ms 降到 185.8 ms，p95 从 217.1 ms
  降到 204.3 ms，导出 PNG 与旧默认值字节级一致。详见
  `docs/depth-bands-sweep-results.md`。两个环境变量旋钮保留为诊断开关。
- RAM 几何流式上传直接填充 wgpu staging 内存，省去中间字节数组的分配与复制，
  保持上传窗口和积压上限。在同一硬件、720p 的两轮完整 `000001` 测试中，
  帧时间中位数从 339–363 ms 降至 197–207 ms，上传量一致且导出 PNG 完全相同。
- 复用常驻紧凑不透明页面的绘制命令，保持原有几何和绘制顺序；相机可见范围、
  绑定或页面上传变化时失效。在 GTX 1650 SUPER、720p 的两轮完整 `vss` 测试中，
  帧时间中位数从约 16.1 ms 降至 13.2–13.7 ms，详见
  `docs/residency-framerate-results.md`。
- **破坏性（0.x）：** `MeshPage` 新增 `instances: Vec<BlockInstance>`，
  `Mesh` 新增 `states: Vec<StateGeometry>` 和 `state_names: Vec<String>`。
  用结构体字面量构造它们代码必须补上这些字段；默认构建下它们为空。
- **破坏性（0.x）：** `MeshBuildOptions` 新增 `structured: bool`。填满每个
  字段的结构体字面量必须设置它；使用 `..Default::default()` 的代码不受影响。
  `RenderStatistics` 新增 `residentLayout`、`arenaCandidateBytes`、
  `stateCandidateBytes`、`pagesTotal`、`pagesFrustum`、`pagesOccluded`、
  `pagesDrawn` 和四个 `gpu*Us` 计时字段；全部带 `#[serde(default)]`，既有
  JSON 仍可解析。
- `RenderErrorCode` 新增 `BillboardUnsupported`。worker 将其映射为 422。
- 新增 `entity-version-check` / `entity-version-audit` 和
  `xtask/data/version_verification.json`：逐族记录 1.20.1 的
  `verified-match` / `verified-legacy` / `verified-renderer` / `explicit-gap`
  状态。`entity-version-check` 不需要 jar，已接入 `cargo xtask check`；
  未登记、缺证据或超出 `gapBudget` 都会失败。`entity-version-audit` 读取矩阵，
  用真实 1.20.1 jar 审计所有带 layer 的 family；新增 self-hosted CI 模板。
  当前 1.20.1 矩阵覆盖 127 个 family：全部已验证，0 个显式缺口，
  `--require-complete` 通过。
- 新增 1.20.1/1.21.11 逐族模型层对比和 1.20.1 版本化几何：从本地重映射的
  1.20.1/1.21.11 client jar 生成 humanoid/monster/animal/horse/sheep/raft 的
  legacy family 和 1.20.1 baby family，拆分对应实体记录，并补齐 1.21.11 记录。
  真实 1.20.1 全实体 fixture 的版本回退 ID 从 55 降到 0，0 缺失贴图；1.20.1
  矩阵 127/127 通过。视觉验收、动画、shader 和方块实体仍不在该门禁内。

### 修复

- `render --auto-policy cost` 不再检查 CPU 型号。`auto-decision` 诊断格式更新为
  第 2 版：参考机的耗时估算移至 `dda.reference`，不再作为本机的后端建议。
- `BLOCKSCOPE_STREAM_TIMING` 补充材质打开、快照、边界及渲染器初始化计时，
  便于区分准备开销与 worker 执行；默认 JSON 和 PNG 输出不变。
- 流式 CPU 网格与渲染复用同线程预算的常驻 worker，减少小批次的线程启动开销；
  保留绘制顺序、取消语义和原有内存窗口，空任务不启动线程。
- 精确 CPU 顶点打包与透明回放复用相机的舍入原点，减少重复计算；
  保持像素结果，不引入逐像素或逐三角形缓存。
- CPU 投影与 GPU 透明面准备先剔除普通背面，再解码顶点，减少不可见面的计算；
  保留 billboard 相机取向、退化回退、透明精度与原有剔除统计。
- 修复含告示牌、旗帜等越界基础模型的大场景强制保留完整网格造成的性能和内存退化；
  CLI 与服务流式路径保留正确取景，补充实体与方块实体层的限制不变。
- 旧版告示牌缺少第一行字段时，自动渲染、CPU 和分带输出仍保留后续行的文字。
- 修正 DDA 侧视时沿方块边缘漏画的问题，并在 CPU 精确模式下保留可无损还原的透明面边界。
- 修正 CPU 与 DDA 在轴对齐共面表面上的遮挡。箱体与箱盖重合区域按原始提交顺序稳定取色，透明层仍使用各自的排序规则。

- 补齐掠夺者手持弩：使用第三人称左右手变换和手臂关节，兼容两种装备格式、
  左右惯用手和已装填箭/烟花模型。修正物品 display 的旋转、缩放和平移顺序；
  缺失物品模型时明确诊断。
- 修复掠夺者误用透明抱臂贴图而丢失手臂：恢复左右独立手臂，按旧版/新版
  保存装备选择垂臂或持弩静态姿态，并跟随头部俯仰。灾厄村民保留原始像素
  尺寸以正确展开 UV，整体缩放交给渲染层；默认隐藏帽子层，幻术师除外。
  同时修正实体方盒在 Y-up 转换后交换的顶面/底面 UV 区域。
- 修复普通立式/墙上告示牌的牌面、立柱、方向和旧版实体贴图 UV；接入正反面
  与旧格式文字、染色、发光描边及长行截断。渲染默认保留方块实体 NBT，显式
  `--ignore-block-entity-nbt` 可禁用文字；含文字时关闭 CLI 网格流式渲染，服务
  对显式流式请求返回错误。悬挂告示牌仍待实现。
- 修复 supervisor 关机时任务结果丢失或重复的问题，覆盖待哈希请求、空闲 worker
  提前退出和结果读取线程的竞态；溢出的内存与超时参数现在会在启动 worker 前被拒绝。
- `render` 与 `serve` 现在拒绝解析后重复的视角角度，避免同一请求覆盖自己的输出文件。

- 修复 `PageMesher` 未校验构建选项：`greedy + structured` 现在返回
  `INVALID_MESH_OPTIONS`，不再产生 quad range 为空的实例。
- 修复物品模型 `transformation` 的组合顺序为 vanilla 的 `T * L * R * S`。
- 修复文本 `center`/`right` 对齐改为按最宽行计算，而不是换行宽度。
- 修复实体上表面的 UV 方向：按 vanilla 的 box-unwrap 映射。
- 修复 GPU f32 安全检查只限制场景跨度：相机中心到场景的距离同样受限，
  远处 `camera_target` 回退到 CPU。
- 修复多视图会话接受无法共享编码缓冲的视图组合：frame origin 或光照
  不一致时拒绝，而不是静默错位。
- 修复视频编码没有超时：所有 ffmpeg 等待都有截止时间，停止读取的编码器
  会被看门狗终止；临时文件只在超过一小时后才作为残留清理。
- 修复 `xtask` 接受未知参数并忽略 `--flag=false`，覆盖率门禁不再可能空跑；
  实体模型转储改用每次运行独立的临时目录并始终重新编译。
- 修复多视图渲染中某个视角 panic 会直接终止 `serve` 进程：该视角现在只让
  本批次返回 `INTERNAL_ERROR`。
- 修复 `supervise` 的 worker 握手与回收会卡死事件循环：等待 `hello` 现在有
  30 秒上限，worker 关闭 stdout 后先 kill 再回收；关停时在途任务不再被静默
  丢弃，全部返回 `SHUTDOWN`。`format` 判定改为与 worker 一致的大小写不敏感，
  `"MP4"` 不会再拿到图片超时。
- 修复物品 quad 采样合并贴图集时未加 `item_offset`：带方块或实体贴图时，掉落物、
  物品展示框、物品附件和物品展示实体都会采样到错误的贴图。
- 修复 state 实例化布局在多 region 场景下除首个 region 外全部读错 side table
  （可见性 mask 与 AO 都取自第一个 region）：逐 region 顶点缓冲改为在 side
  offset 重定位之后创建。新增跨两个 region key 的字节一致性测试。
- 修复分页交互预览丢失玻璃、水和冰等半透明方块：接入 WBOIT 合成，
  半透明页面与不透明页面共用常驻预算，换入换出与主机缓存保留完整材质层；
  预算不足时整页保持缺失，避免只显示同页的不透明部分。
- 实体 box 的正负 inflate 不再改变 UV 展开尺寸，零厚度部件保留有效面。
  已注册动物增加保存的负数 `Age` 幼体选择。
- 补齐已引用怪物的静态模型，恢复 builtin catalog 加载；ghast/elder 用 renderer
  scale 保留原始 UV 尺寸，Breeze 支持按纹理槽指定图集尺寸。接入船/竹筏、普通矿车
  和载荷矿车；完整版本并集和视觉验收仍未完成。
- 模型审计拒绝额外部件/纹理槽、未支持的部件和 UV scale、family translation
  以及不一致的 overlay 变换；box 使用容差内一对一匹配。
- 注册掉落物，接入 ground 模型和确定性数量堆叠；空栈不再修复成伪造物品，
  特殊物品几何缺失仍有明确诊断。已用 26.2 苹果/石头贴图验证，完整版本和视觉验收待补。
- `--force-limits` 现在同时提高 entity mesh 的 quad/vertex 上限。96 个 region、
  196,147 个掉落物的压测 fixture 已成功渲染 550 万个三角形，不再被默认实体上限拒绝。
- 载荷矿车支持默认方块状态、保存的 `DisplayOffset` 和 vanilla block-display
  变换顺序；补入 TNT、发光展示框、钓鱼浮标和不可见实体。新增包含边界的
  数值 `gte` 谓词，修正河豚膨胀状态的钳制。
- texture selector case 现在同时匹配带/不带 `minecraft:` 前缀，修正猫/狼变体
  和羊驼地毯装备；selector 支持位域 mask/shift，用于打包的马毛色，并兼容
  画作的 `Facing`/`facing`。
- 支持 1.20-1.21.1 旧实体 ID：通用 boat/chest_boat 按 `Type` 选木材并区分
  竹筏几何，旧版 potion 投射物，display 实体版本下限回到 1.20，以及画作的
  `variant`/旧版 `Motive` 字段。新增 124 个 region、198,556 个实体的 1.20.1
  投影 opt-in 测试，渲染超过 1300 万三角形。
- 新增 `cargo xtask entity-fixture-audit`：直接解析真实 litematic 的实体 NBT，
  报告未知 ID、版本/变体回退、selector 未覆盖值和模型未消费的 NBT key。
  1.20.1 全实体投影当时报告 124 个 ID、55 个版本回退 ID、0 个 selector 未覆盖值，
  并列出剩余的动态/附件缺口；后续 1.20.1 逐族对比把版本回退降为 0。
- 新增第一层类型化 `EntityState`：经验球按 `Value` 选择 vanilla 16px sprite，
  使用 0.3 渲染缩放和垂直中心，并按版本解析旧/26.2 贴图路径；interaction
  的保存 `width`/`height` 覆盖 registry 0x0 碰撞箱，缺失时使用 vanilla 1x1。
- 雪傀儡保存的 `Pumpkin` 现在渲染为 vanilla 雕刻南瓜头部层：head 部件变换、
  0.34375 格抬升、180 度 Y 旋转和 0.625 缩放。数值型 attachment source
  不再被当成损坏的方块 NBT，而是回退到声明的默认方块状态。
- 熔炉矿车根据保存的 `Fuel` 推导熔炉 `lit` 显示状态，block-state 收集阶段
  会提前包含点亮模型。
- 新增整模型贴图 overlay，并接入 1.20.1 马匹打包 `Variant` 高位的纹路：
  white、whitefield、whitedots、blackdots，baby 使用独立纹路贴图。没有
  `default` 的可选 selector 不再被 audit 误报为未覆盖值。
- 按 26.2 baked layer 重建 shulker 模型（`y_up = 24 - y_down`），并用保存的
  `Peek` 实现 vanilla 的 lid 枢轴抬升和 PI/8 旋转。`AttachFace` 使用 26.2
  的反向面四元数绕方块中心铰点旋转。
- 把剩余观测到的 NBT 状态纳入类型化层：区域云 color/duration/particle/radius、
  唤魔者尖牙 warmup、烟花 `ShotAtAngle` 和掉落物 `Age`。这些是动态、粒子或
  相机相关值，不产生独立静态几何。1.20.1 fixture audit 现在为 0 个未消费 key。
- 新增版本化实体贴图别名表和 `entity-fixture-audit --jar` 贴图校验。应用各版本
  路径后，1.20.1、1.21.11 和 26.2 client jar 对该 fixture 都报告 0 个缺失实体
  贴图。material cache key 现在包含 data version。
- 本地模型 dumper 兼容旧版没有 `xScale`/`yScale`/`zScale` 的 `PartPose`。
  本地重映射后的 1.20.1 和 1.21.11 client jar 均已能 dump
  `ModelLayers.SHULKER`，几何都与 26.2 层一致。
- 将 26.1、26.2、26.3 视为同一实体契约：26.2-only 记录下探到 data version
  4786，26.2 上限记录扩展到 5023。新增回归测试确认所有 26.2 非玩家 ID 在
  4786、4903、5023 都无版本回退且解析结果一致。旧版经验球和 phantom 记录
  在 26.1 前拆分。

- 兼容 SlopeCraft 5.x 写出的 `.litematic`：当 `BlockStates` 长度超过 packed
  word 数且尾部全为零时，截断填充并继续解析，产出
  `BLOCK_STATE_PADDING_IGNORED` 警告；默认解压后 NBT 上限提高到 512 MiB。
- `--force-limits` 现在把 NBT tag 上限提高到 100,000,000，便于加载实体密集的
  压测文件。

### 已知问题

- 2026-12-07 的实体投影测试发现：雪傀儡的 `Pumpkin` 方块附件默认状态缺少
  `facing`，而 1.20.1 的 `minecraft:carved_pumpkin` 只定义 `facing=...`
  变体，导致模型解析失败并退化为颜色方块（渲染报告 `missing models 1`）。
  计划改为 `minecraft:carved_pumpkin[facing=north]`，并让雪傀儡测试使用真实
  `facing` 变体资源包。告示牌文字和类型化几何仍属于待办的
  `block-entity-details`，因此 `sign_test` 目前只验证 fallback 板状几何。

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

# Spec: entity-models-humanoid

**状态:** 待评审  
**模块:** `entity-models-humanoid`  
**能力图:** `tasks/entity-rendering-capability-map.md`  
**依赖:** `entity-catalog`, `entity-materials`, `entity-mesh`, `item-models`（均已实现）  
**阻塞:** `entity-models-animal`, `entity-models-monster`, `entity-models-misc`

## Objective

用逐实体、逐变体的精确模型替换 humanoid seed family，覆盖 1.20–1.21.11 与
26.1–26.3 并集中的所有人形实体：

- 标准 humanoid 网格：头、帽层、身体、手臂、腿；玩家专属的夹克/袖子/裤层
  不在本模块范围内。
- 僵尸、骷髅、村民、灾厄村民、女巫、猪灵、巨人、假人和其变体的独立模型族。
- 成人/婴儿、职业/类型/等级、外层、帽子、手臂姿态等静态变体。
- 每个模型族记录来源版本、审核状态和缺口；覆盖率门禁按实体 id 和变体计算。
- 用本地 client jar 的 `javap` 输出做几何审计；仓库只提交归一化后的
  catalog JSON，不提交 jar、反编译源码或贴图。

本模块不实现动画、粒子、AI、碰撞或玩家皮肤网络查询。

## Data Source Policy

已确认：

- 26.2 几何从本地 client jar 派生；通过 Java 反射读取
  `LayerDefinition` / `MeshDefinition` / `PartDefinition` / `CubeDefinition`
  的私有字段，归一化后写入仓库的模型 JSON。`javap` 只用于定位类和方法。
- 1.20–1.21.11 的差异使用公开版本事实和本地私有 `.litematic` 交叉验证；
  当前没有对应的 client jar。
- 仓库不提交：jar、`.class`、反编译 Java 源码、Minecraft 贴图、资源包、
  真实 `.litematic`。
- 审计工具是本地工具，不进入 CI 必需路径；CI 只校验仓库内的 JSON schema
  和 reviewed 状态。
- 模型 JSON 的 `notes` 记录来源版本和审计命令；审核人负责确认差异。

## Scope

### In scope

- `crates/entity/data/entities/humanoid/**` 和
  `crates/entity/data/models/humanoid/**` 的精确数据。
- 标准 `HumanoidModel` 基础网格和全部 humanoid 子类。
- 成人/婴儿几何、外层、帽子、职业/类型/等级贴图和静态姿态。
- `PartsVariant` 的条件贴图选择器（职业、类型、等级、外层等）。
- `PoseRules` 的静态姿态绑定；必要时增加逐部件 scale。
- `xtask entity-model-audit` 和 `xtask entity-model-dump`。
- 合成 fixture、golden PNG/OBJ、真实 jar 审计、覆盖率更新。
- `docs/entity-catalog.md`、`docs/entity-mesh.md`、`CHANGELOG*.md` 的更新。

### Out of scope

- 玩家实体和玩家皮肤网络查询；`minecraft:player` 继续走未知实体回退。
- 其他模型族：动物、怪物、杂项。
- 方块实体几何和细节。
- 动画、走路摆动、攻击/受伤/死亡动画、粒子、发光、附魔光效。
- 生物群系 colormap；草/树叶 tint 保持现有固定 plains 颜色。
- 自定义/模组 humanoid 注册表。

## Entity Inventory

首发 union 的 humanoid 实体：

| Entity id | 版本 | 备注 |
| --------- | ---- | ---- |
| `minecraft:zombie` | 1.20+ | adult/baby |
| `minecraft:husk` | 1.20+ | adult/baby |
| `minecraft:drowned` | 1.20+ | adult/baby + outer layer |
| `minecraft:zombie_villager` | 1.20+ | adult/baby + type/profession/level |
| `minecraft:zombified_piglin` | 1.20+ | adult/baby |
| `minecraft:skeleton` | 1.20+ | adult |
| `minecraft:stray` | 1.20+ | adult + overlay |
| `minecraft:bogged` | 1.21+ | adult + overlay |
| `minecraft:parched` | 26.2+ | adult |
| `minecraft:wither_skeleton` | 1.20+ | adult |
| `minecraft:villager` | 1.20+ | adult/baby + type/profession/level |
| `minecraft:wandering_trader` | 1.20+ | adult |
| `minecraft:pillager` | 1.20+ | adult |
| `minecraft:vindicator` | 1.20+ | adult |
| `minecraft:evoker` | 1.20+ | adult |
| `minecraft:illusioner` | 1.20+ | adult |
| `minecraft:witch` | 1.20+ | adult + hat |
| `minecraft:piglin` | 1.20+ | adult/baby |
| `minecraft:piglin_brute` | 1.20+ | adult |
| `minecraft:giant` | 1.20+ | adult, renderer scale 6 |
| `minecraft:mannequin` | 26.2+ | 玩家式模型；profile/skin 特殊处理 |

`minecraft:armor_stand` 仍在 `entity-models-misc`，但可复用本模块的标准
humanoid 基础网格和附件规则。`minecraft:player` 不在范围内。

26.2 新增的 `mannequin` 是装饰实体，不是 `PlayerEntity`，因此必须覆盖。
它的皮肤来自 `profile` 组件或默认皮肤；不在本模块做网络查询，只使用
资源包内 `entity/player/{wide,slim}/*.png` 的默认皮肤和 NBT 中可离线解析的
profile 名称。

## Variant Matrix

### Geometry / pose variants

| Family | Variants | Predicate |
| ------ | -------- | --------- |
| `humanoid` | adult, baby | `IsBaby` |
| `zombie` | adult, baby | `IsBaby` |
| `husk` | adult, baby | `IsBaby` |
| `drowned` | adult, baby | `IsBaby` |
| `zombie_villager` | adult, baby | `IsBaby` |
| `zombified_piglin` | adult, baby | `IsBaby` |
| `skeleton` | adult | — |
| `stray` | adult | — |
| `bogged` | adult | — |
| `parched` | adult | — |
| `wither_skeleton` | adult | — |
| `villager` | adult, baby | `IsBaby` |
| `wandering_trader` | adult | — |
| `pillager` | adult | — |
| `vindicator` | adult | — |
| `evoker` | adult | — |
| `illusioner` | adult | — |
| `witch` | adult | — |
| `piglin` | adult, baby | `IsBaby` |
| `piglin_brute` | adult | — |
| `giant` | adult | — |
| `mannequin` | adult wide, adult slim | profile model type |

婴儿模型必须使用婴儿几何（26.2 的 `Baby*Model` / `createBabyArmorMesh`），
不能用成人模型加 0.5 scale 近似。1.20 中只有 scale 的实体在对应版本条目中
记录其真实来源。

### Texture variants

| Entity | Texture selection |
| ------ | ----------------- |
| villager | type (7) × profession (14) × level (0–5) |
| zombie_villager | type (7) × profession (14) × level (0–5) |
| drowned | base + outer layer |
| stray | base + overlay |
| bogged | base + overlay |
| mannequin | wide/slim default skin or offline profile name |
| others | 单一基础贴图，成人/婴儿分别选择 |

职业/类型/等级是材质选择，不是独立几何变体；它们不计入
`variant_count`，但必须在 `textureSelectors` 中逐项覆盖并审核。

### Static pose variants

- 所有 humanoid：`Rotation[0]` yaw、`Rotation[1]` pitch、head 跟随 pitch。
- `Pose`（如果 NBT 存在）：standing、sneaking、swimming、fall_flying、
  sleeping；只读取静态值，不播放过渡动画。
- `zombie` / `husk` / `drowned` / `zombified_piglin`：手臂前伸的固定旋转
  （`fixedRotations`）。
- `skeleton` / `stray` / `bogged` / `parched` / `wither_skeleton`：默认垂臂；
  保留原版固定偏移。
- `villager` / `wandering_trader` / `zombie_villager`：交叉手臂和头部姿态。
- `pillager` / `vindicator` / `evoker` / `illusioner`：交叉手臂、施法手臂
  或默认姿态由 NBT 静态字段选择。
- `witch`：鼻子、帽子和手臂姿态。
- `piglin` / `piglin_brute` / `zombified_piglin`：耳朵、獠牙和手臂姿态。
- `mannequin`：`Pose`、`HiddenLayers`、`MainHand` 和 profile model type。

所有姿态只允许读取 NBT 和实体 `rotation`；禁止读取 tick、walk animation、
age、随机数或系统时钟。

## Required entity-catalog delta

### Conditional texture selectors

`PartsVariant` 当前只有固定 `textures`。村民职业/类型/等级、溺水者外层、
流浪者/沼泽骷髅 overlay 需要按 NBT 选择贴图槽。新增：

```json
{
  "kind": "parts",
  "family": "villager_adult",
  "textures": [
    "entity/villager/type/plains",
    "entity/villager/profession/nitwit",
    "entity/villager/profession_level/stone"
  ],
  "textureSelectors": [
    {
      "slot": 0,
      "source": "VillagerData.type",
      "cases": {
        "desert": "entity/villager/type/desert",
        "jungle": "entity/villager/type/jungle",
        "plains": "entity/villager/type/plains",
        "savanna": "entity/villager/type/savanna",
        "snow": "entity/villager/type/snow",
        "swamp": "entity/villager/type/swamp",
        "taiga": "entity/villager/type/taiga"
      },
      "default": "entity/villager/type/plains"
    },
    {
      "slot": 1,
      "source": "VillagerData.profession",
      "cases": {
        "armorer": "entity/villager/profession/armorer",
        "butcher": "entity/villager/profession/butcher",
        "cartographer": "entity/villager/profession/cartographer",
        "cleric": "entity/villager/profession/cleric",
        "farmer": "entity/villager/profession/farmer",
        "fisherman": "entity/villager/profession/fisherman",
        "fletcher": "entity/villager/profession/fletcher",
        "leatherworker": "entity/villager/profession/leatherworker",
        "librarian": "entity/villager/profession/librarian",
        "mason": "entity/villager/profession/mason",
        "nitwit": "entity/villager/profession/nitwit",
        "none": "entity/villager/profession/nitwit",
        "shepherd": "entity/villager/profession/shepherd",
        "toolsmith": "entity/villager/profession/toolsmith",
        "weaponsmith": "entity/villager/profession/weaponsmith"
      },
      "default": "entity/villager/profession/nitwit"
    },
    {
      "slot": 2,
      "source": "VillagerData.level",
      "cases": {
        "1": "entity/villager/profession_level/stone",
        "2": "entity/villager/profession_level/iron",
        "3": "entity/villager/profession_level/gold",
        "4": "entity/villager/profession_level/emerald",
        "5": "entity/villager/profession_level/diamond"
      },
      "default": null
    }
  ]
}
```

规则：

- `slot` 必须在 `textures` 范围内；重复 slot 报错。
- `source` 必须是有效 `NbtPath`；`cases` 的 key 非空且唯一。
- 标量值转字符串匹配：byte/short/int/long/string；命名空间会被剥离。
- 匹配按 `cases` 精确匹配；缺失或未知值使用 `default`。
- `default = null` 表示该槽在本次解析中不存在，不是缺失贴图。
- `textureTints` 仍按槽位应用；selector 只替换路径。
- `EntityMaterialKey` 必须包含所有 selector 的解析结果，避免不同职业复用
  错误材质。
- `EntityTexture` 新增 `optional: bool`；可选槽不存在时，引用该槽的 box
  不生成几何且不产生缺失贴图诊断。
- `Resolver` 的选择结果写入 `ResolvedEntityMaterial.textures`，顺序与
  `textures` 一致。
- 外部资源包缺少 selector 路径时，按现有已知实体缺失贴图规则回退中性灰。

### Per-part scale

部分 humanoid 静态姿态（例如 sleeping、swimming）需要部件级 scale。若现有
`PoseRules.scale_bindings` 只能缩放整个实体，则新增：

```json
"partScales": [
  { "part": "head", "source": "Pose", "equals": "sleeping", "scale": [1.0, 0.8, 1.0] }
]
```

- 只允许有限正数 scale；缺失值使用 `[1, 1, 1]`。
- 该 delta 只在确实需要时实现；不得用它代替婴儿几何。

## Model Data Layout

```text
crates/entity/data/entities/humanoid/
  zombie.json
  skeleton.json
  villager.json
  illager.json
  piglin.json
  misc.json
crates/entity/data/models/humanoid/
  humanoid.json
  zombie.json
  skeleton.json
  villager.json
  illager.json
  piglin.json
  mannequin.json
```

- 每个文件带 `schemaVersion`，字段 camelCase，未知字段拒绝。
- 同一实体 id 允许多个不重叠版本条目；1.20–1.21.11 与 26.1–26.3 的
  模型/贴图差异使用独立条目。
- 每个 family 必须有 `sourceVersion`、`reviewed` 和 `notes`；reviewed 只在
  几何、UV、纹理尺寸和静态姿态全部核对后设为 true。
- 模型 JSON 不包含贴图数据或 Java 源码。
- 单文件超过 800 行时按子族拆分。

## Model Audit Tooling

新增 `xtask` 命令：

```text
cargo xtask entity-model-audit --jar <client.jar> [--entity <id>] [--family <id>]
cargo xtask entity-model-dump --jar <client.jar> --class <internal/class/Name> --libraries <dir>
```

### Dump

- 读取 `MINECRAFT_CLIENT_JAR` 或 `--jar`，用 Java 反射调用模型类的
  `createBodyLayer` / `createMesh`，读取 `LayerDefinition` 的私有
  `mesh`、`material` 和 `PartDefinition` 的 `partPose`、`cubes`、
  `children`。
- `--libraries` 指向 26.2 的库目录（JOML、Guava、DFU、fastutil、Gson、
  commons-lang3、authlib、Netty）；版本从官方 version JSON 读取。
- 输出原始模型空间 JSON；Rust/脚本再做 Y-up、脚底 0 和角度转换。
- 不写入仓库；不输出 Java 源码、常量池全文或贴图内容。

### Audit

- 对每个已注册 humanoid family 找到对应模型类和 `createBodyLayer`。
- 调用 dump 并归一化后与 catalog 的 `ModelFamily` 逐项比较：
  - family id、纹理尺寸、部件名和父子关系；
  - pivot、rotation、box from/to、uv、inflate、mirror；
  - `visibleWhen` 和静态 pose 的固定角度。
- 输出缺失、额外、数值不一致和无法解析的调用；退出码非零表示有差异。
- 无法静态解析的模型（条件几何、`MeshTransformer`、无法加载的库）输出
  `unsupported`，要求人工审核，不得静默通过。
- 审计不比较动画、光照、渲染层顺序或 `setupAnim` 中依赖时间的值。

### Version coverage

- 26.2 条目必须通过 audit。
- 1.20–1.21.11 条目在 `notes` 记录公开来源和人工核对结果；没有 jar 时
  audit 只检查 schema 和 reviewed 标记。
- `cargo xtask entity-coverage --require-complete` 继续作为发布门禁；本模块
  完成 humanoid 后才允许 humanoid 部分变绿。

## Geometry Requirements

### Standard humanoid

- 基础层：`head`, `hat`, `body`, `right_arm`, `left_arm`, `right_leg`,
  `left_leg`。
- `hat` 使用原版 inflate 和可见性；玩家专属的 jacket/sleeve/pants 层不在
  标准 humanoid 基础网格中，必须由需要的子类单独建模。
- 归一化：原版模型空间 Y 向下，转换到本项目的 Y 向上、脚底 `y = 0`；
  `x`/`z` 保持原值，旋转从弧度转换为度。
- 贴图尺寸、UV 原点和 mirror 与 jar 反射 dump 完全一致。
- 手臂/腿的 pivot 和默认 rotation 与 dump 一致。

### Zombie family

- `ZombieModel` 的手臂前伸角度、身体倾斜和婴儿几何逐项核对。
- `DrownedModel` 的 outer layer 使用第二贴图槽，外层 box 与基础 box 的
  inflate 一致。
- `ZombieVillagerModel` 使用村民几何和僵尸姿态；职业层沿用村民 selector。

### Skeleton family

- `SkeletonModel`、`StrayModel`、`BoggedModel`、`ParchedModel`、
  `WitherSkeletonModel` 的独立几何和 overlay。
- 1.20 与 26.2 的骷髅贴图尺寸差异必须由独立 family 条目表达。

### Villager family

- `VillagerModel` 的 head、nose、body、robe、arms、legs、hat、hat_rim。
- 成人/婴儿独立几何。
- 职业/等级层使用原版 layer 模型和 inflate；不得把职业贴图直接覆盖到
  基础贴图上造成双重绘制。
- `VillagerData.type`、`profession`、`level` 的 selector 覆盖所有原版值。

### Illager family

- `IllagerModel` 的 head、nose、body、arms、legs、crossed arms。
- `WitchModel` 的 hat、nose、warts 和手臂姿态。
- `IllagerRenderer` 的武器/手臂静态姿态由 NBT 选择。

### Piglin family

- `PiglinModel` 的 ears、tusks、body、arms、legs 和婴儿几何。
- `PiglinBruteModel`、`ZombifiedPiglinModel` 的独立贴图和姿态。
- 耳朵/獠牙的 UV 与 jar audit 一致。

### Giant

- 使用 zombie humanoid 几何，renderer scale 6；在 family 或变体中显式记录
  scale，不修改实体 NBT 语义。

### Mannequin

- 使用 wide/slim 两套玩家式几何，纹理尺寸 64x64。
- 默认皮肤从资源包 `entity/player/{wide,slim}/*.png` 选择；profile 名称
  可离线解析时优先，否则回退默认皮肤并诊断。
- `HiddenLayers`、`Pose`、`MainHand` 只影响静态可见性和姿态。
- 不做网络皮肤查询；缺失皮肤使用已知实体中性灰，不阻塞其他 humanoid。

## Attachments

- 僵尸/骷髅/猪灵/村民/灾厄村民/假人的手部和盔甲附件使用现有
  `PartsVariant.attachments`。
- 附件 `TransformSpec` 使用模型单位；装备槽映射：
  `HandItems[0]`、`HandItems[1]`、`ArmorItems[0..3]`。
- 手持物品使用对应的第三人称左右手 display 上下文和原版手持层矩阵；
  普通附件默认仍为 `Fixed`。主手/副手和手臂姿态由保存数据决定，不播放挥动动画。
- 物品 special 没有 handler 时保留描述符并诊断，不生成错误几何。

## Diagnostics

新增或复用稳定 code：

| Code | 含义 |
| ---- | ---- |
| `ENTITY_MODEL_AUDIT_MISMATCH` | jar audit 与 catalog 不一致 |
| `ENTITY_MODEL_AUDIT_UNSUPPORTED` | 模型包含无法静态解析的构造 |
| `ENTITY_MODEL_TEXTURE_SELECTOR` | selector slot/path/case 非法 |
| `ENTITY_MODEL_OPTIONAL_TEXTURE` | 可选贴图槽缺失但被非可选 box 引用 |
| `ENTITY_MODEL_MANNEQUIN_SKIN` | 假人 profile/皮肤无法离线解析 |

- 模型数据错误在 catalog 加载时拒绝，不进入渲染。
- 运行时缺失贴图/附件只产生诊断，不 panic。
- 诊断顺序固定：文件顺序、实体顺序、部件/box 顺序。

## Testing Strategy

- **Schema:** selector slot、重复 case、空 case、无效路径、default null、
  tint 长度、版本重叠。
- **Audit:** 26.2 每个 humanoid family 通过；故意改一个 pivot/UV 后 audit
  失败；helper 方法模型报告 unsupported。
- **Geometry:** 标准 humanoid 7 个基础部件的 box 数量和 UV；子类覆盖层单独验证。
- **Variants:** 每个成人/婴儿、职业/类型/等级、overlay 的材质 key 唯一。
- **Pose:** 僵尸前伸手臂、村民交叉手臂、骷髅垂臂、sleeping/swimming。
- **Attachments:** 手持物品和四件盔甲的位置、旋转、缺失 item snapshot。
- **Mannequin:** wide/slim、默认皮肤、未知 profile 回退。
- **Golden:** 每个子族至少一个 PNG；标准 humanoid 一个 OBJ/PLY。
- **Coverage:** humanoid 实体、变体和 family 全部 reviewed；selector 覆盖
  所有原版值。
- **Real jar:** `MINECRAFT_CLIENT_JAR` 存在时 audit 和贴图加载零缺失。
- **Concurrency:** 多个 humanoid 并发 mesh 构建确定性一致。

## Commands

```powershell
cargo test -p blockscope-entity
cargo test -p blockscope-material
cargo test -p blockscope-entity-mesh
cargo test -p blockscope-cli
cargo xtask entity-model-audit --jar <client.jar> --entity minecraft:zombie
cargo xtask entity-model-dump --jar <client.jar> --class net.minecraft.client.model.HumanoidModel --method createMesh --libraries <dir>
cargo xtask entity-coverage
cargo xtask check
```

## Project Structure

```text
crates/entity/data/entities/humanoid/*.json
crates/entity/data/models/humanoid/*.json
crates/entity/src/catalog.rs                 include list and validation
crates/entity/src/variant.rs                 texture selectors / part scales
crates/material/src/entity/catalog.rs        selector resolution and keys
crates/material/src/entity/types.rs          optional texture slot
crates/entity-mesh/src/parts.rs              skip optional absent boxes
crates/entity-mesh/src/attachment.rs         equipment attachment slots
xtask/src/model_audit.rs                     reflection dumper wrapper and comparator
xtask/tools/ModelDump.java                   local reflection dumper
xtask/src/main.rs                            usage and dispatch
```

## Boundaries

- **Always:** 失败有诊断；模型数据 reviewed 后才计入覆盖率；不提交
  Minecraft 资产；更新 `tasks/todo.md`。
- **Ask first:** 新增 workspace crate；修改 `PartsVariant`/`EntityTexture`
  API；增加 `xtask` 依赖；调整覆盖率门禁；实现 mannequin 皮肤策略。
- **Never:** 提交 jar、`.class`、反编译源码或贴图；在渲染阶段加载文件；
  读取系统时钟或随机数；用同族近似模型替代独立变体；静默跳过未知
  humanoid；复制 Mojang 代码或资产。

## Success Criteria

- [ ] 所有 humanoid 实体和几何变体有独立 family，且 reviewed。
- [ ] 标准 humanoid 基础网格和子类覆盖层的 pivot、box、UV 与 26.2 dump 一致。
- [ ] 1.20–1.21.11 差异有独立版本条目和来源记录。
- [ ] 村民/僵尸村民的 type/profession/level selector 覆盖全部原版值。
- [ ] 成人/婴儿使用各自精确几何，不使用 0.5 scale 近似。
- [ ] 外层、overlay、帽子和假人皮肤正确。
- [ ] 静态姿态、附件和手持物品位置正确。
- [ ] 缺失贴图/皮肤/物品有诊断和回退。
- [ ] `cargo xtask entity-model-audit` 对 26.2 humanoid 全绿。
- [ ] `cargo xtask entity-coverage --require-complete` 的 humanoid 部分变绿。
- [ ] `cargo xtask check` 通过。
- [ ] 人工评审 spec 后才进入实现。

## Open Questions

1. 是否接受把 `mannequin` 归入 humanoid，并用默认皮肤/离线 profile 名称
   而不是网络查询？本 spec 建议接受。
2. 是否接受 `textureSelectors` 作为通用材质选择机制，而不是为每个村民
   职业定义独立实体变体？本 spec 建议接受，以避免 100+ 重复几何变体。
3. 1.20–1.21.11 的几何差异没有本地 jar；是否接受公开版本事实 + 人工核对
   作为来源记录？本 spec 建议接受，并在 `notes` 中记录每个差异。
4. 是否为 `mannequin` 的默认皮肤建立独立 synthetic fixture，而不提交
   Minecraft 皮肤？本 spec 建议是。

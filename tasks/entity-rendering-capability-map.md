# Capability Map: 实体渲染

**状态:** 已批准  
**日期:** 2026-11-08  
**目标版本:** 1.20–1.21.11 与 26.1–26.3 的并集；按显式的实体注册表维护  
**发布门禁:** 注册表 100% 精确模型覆盖，且方块实体全部细节完成后才发布

## 目标

让 `.litematic` 中的 `Entities` 列表和方块实体都进入渲染管线：

- 每个原版实体 id 和每个变体都有独立精确模型，按位置、朝向和变体渲染为静态姿态。
- 方块实体从近似盒升级为类型化模型和细节。
- 模型几何内置，贴图优先从 client jar / 资源包读取，缺失时退化为纯色。
- 输出覆盖 PNG、MP4/GIF、OBJ/PLY、manifest、CLI、serve/supervise 和 worker。

## 范围定义

- **全量原版实体:** 由仓库内的 `entity-registry` 显式列出的所有 `minecraft:*` id 和变体；未列出的 modded/未知 id 使用通用占位盒并产生诊断。
- **精确模型:** 每个实体和变体独立建模，包含部件层级、box、UV 和静态姿态；不使用同族近似模型替代。
- **多版本:** 首发窗口为 1.20 到最新稳定版的并集；注册表记录每个 id/变体的适用版本，覆盖门禁按注册表并集计算。新增版本通过显式扩展注册表进入范围。
- **变体:** 几何按变体独立定义；颜色、材质、职业等由 NBT 字段和贴图选择。
- **静态姿态:** 只读取 NBT 中的位置、朝向和静态变体字段；不播放动画。
- **贴图来源:** `assets/minecraft/textures/entity/**`，通过现有 `AssetSource` / `TextureSet` 加载；仓库不提交 Minecraft 资产。
- **测试样本:** 仓库只提交合成 NBT 和合成资源包；真实 `.litematic` 由维护者在本地验证，不进入仓库。
- **玩家排除:** Litematica 保存实体时使用 `EntityUtils.NOT_PLAYER`，因此
  `minecraft:player` 不会出现在 `Entities` 列表；玩家不在实体渲染范围内。

## 非目标

- 实体动画、粒子、碰撞、AI 和 tick 执行。
- 容器内物品内容（箱子、木桶等内部物品不可见）。
- modded/自定义实体注册表；只做通用占位盒。
- 生物群系着色、完整光照传播、阴影，以及完整光照模拟（包括发光的完整光照模拟）；但在所需资料充足时，静态 `Glowing` 轮廓列为目标（尚未完成）。

## 模块

| Module id                    | Responsibility                                                                                                       | Depends on                                             |
| ---------------------------- | -------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------ |
| `entity-data`                | 解析 `Entities` NBT 为 `Entity` IR（id、位置、朝向、变体字段、原始 NBT）；限制、诊断、统计、hash、manifest       | —                                                      |
| `entity-catalog`             | 显式实体/变体注册表、模型 DSL、变体谓词、覆盖率检查、未知实体回退                                              | `entity-data`                                          |
| `entity-materials`           | 实体贴图路径解析、变体贴图、tint、资源包加载、缺失回退色、`EntitySnapshot`，与现有 `TextureSet` 共享                  | `entity-catalog`                                       |
| `text-rendering`             | 字体图集、文本布局、文本 quad；供告示牌和 `text_display` 共用                                                       | `material`, `mesh`                                     |
| `item-models`                | 物品模型/贴图解析、物品网格、装备和展示物品附件                                                                     | `material`, `mesh`, `scene`                            |
| `entity-mesh`                | 实体模型转 quad、世界变换、按 page 放置、包围盒、统计、OBJ/PLY、方块显示路径，并与方块 Mesh 合并                    | `entity-data`, `entity-catalog`, `entity-materials`, `text-rendering`, `item-models` |
| `entity-models-humanoid`     | 玩家、僵尸、骷髅、村民、灾厄村民、女巫等人形实体的精确模型和变体                                                | `entity-catalog`, `entity-mesh`                        |
| `entity-models-animal`       | 牛、猪、羊、马、狼、猫、鸡、鱼等动物实体的精确模型和变体                                                        | `entity-catalog`, `entity-mesh`                        |
| `entity-models-monster`      | 苦力怕、蜘蛛、末影人、史莱姆、幻翼等非人形怪物实体的精确模型和变体                                              | `entity-catalog`, `entity-mesh`                        |
| `entity-models-misc`         | 船、矿车、投射物、物品实体、经验球、展示框、盔甲架等剩余实体的精确模型和变体                                    | `entity-catalog`, `entity-mesh`                        |
| `block-entity-models`        | 告示牌、旗帜、头颅、讲台、信标、潜影盒、潮涌核心、钟等类型化几何；共享 box/UV 图元                            | `entity-mesh`（共享图元）                              |
| `block-entity-details`       | 告示牌文字、旗帜图案、头颅皮肤、展示物品等依赖 NBT 的细节                                                        | `block-entity-models`, `entity-materials`, `text-rendering`, `item-models` |
| `entity-integration`         | CLI/serve/worker 选项与 DTO、manifest schema、scene hash 版本、相机 bounds、文档、协议兼容、golden 语料和性能门禁 | 全部渲染模块                                           |

## 构建顺序

1. `entity-data`: 让 `inspect` / `validate` / `stats` 看到真实实体数据（已完成）。
2. `entity-catalog`: 注册表、模型 DSL、变体谓词和覆盖率工具（已完成）。
3. `entity-materials`: 贴图解析、资源包加载、tint 和纯色回退契约（已完成）。
4. `text-rendering` + `item-models`: 文本和物品两个共享渲染子系统（均已完成；
   物品 special 几何由后续模块注册）。
5. `entity-mesh`: 先用占位盒打通实体从 NBT 到 PNG/OBJ 的端到端渲染，再接入精确模型、方块显示和附件（已完成管线；精确模型待后续模块）。
6. `entity-models-*`: 按实体族并行补齐精确模型和变体。
7. `block-entity-models` + `block-entity-details`: 方块实体几何、文字、图案和皮肤。
8. `entity-integration`: 协议、文档、golden、性能、100% 实体覆盖和方块实体细节门禁。

每个模块单独走 Specify -> Plan -> Tasks -> Implement，并在实现前评审该模块的 spec。

2026-12-26 已确认完成范围同时包含实体和方块实体，以下补充规格已批准。
批准规格不代表实现或视觉验收已完成：

| Module id | 已批准规格 |
| --- | --- |
| `block-entity-models` | [类型化几何](block-entity-models-spec.md) |
| `block-entity-details` | [文字、图案、皮肤与可见物品](block-entity-details-spec.md) |
| `entity-integration` | [全调用端集成与完成门禁](entity-integration-spec.md) |

## 垂直切片

| Slice | 可验证结果                                                                 |
| ----- | -------------------------------------------------------------------------- |
| S1    | 合成 litematic 的实体被解析、计数、写入 hash/manifest；`inspect` 可见      |
| S2    | 注册表驱动的占位盒端到端渲染；相机 bounds 覆盖实体                         |
| S3    | 实体贴图和纯色回退生效；候选贴图路径按版本回退                             |
| S4    | 文本布局、物品模型和方块显示三个共享子系统完成                             |
| S5    | 人形、动物、怪物、杂项四个模型族各自完成精确模型和变体                     |
| S6    | 方块实体类型化几何替代静态盒                                              |
| S7    | 告示牌文字、旗帜图案、头颅皮肤、文本显示和物品附件生效                     |
| S8    | CLI/serve/worker、文档、golden、性能门禁、100% 实体覆盖和方块实体细节报告全部通过 |

## 关键决策

1. **默认开启实体渲染。** `render` / `mesh` / `serve` 默认包含实体；这改变了现有输出和协议行为，`entity-integration` 需要决定是否提升 engine protocol 版本。
2. **内存与 NBT 保留策略。** 渲染只需要 id、位置、朝向和变体字段；`inspect` / `stats` 可能需要完整 NBT。计划增加独立的实体 NBT 跳过/保留开关，并计入内存预算。
3. **单独的渲染包围盒。** 方块 bounds 保持不变，新增实体/渲染 bounds 供相机和输出使用，避免实体改变方块统计语义。
4. **100% 覆盖门禁。** 发布前，注册表中的每个原版 id 和变体都必须有独立精确模型；覆盖率报告是发布产物，未知/modded id 不计入。
5. **版本窗口。** 首发注册表覆盖 1.20–1.21.11 与 26.1–26.3 的并集；26.1 的模型/贴图更新需要版本化模型族，不能只维护一套。
6. **方块实体细节纳入门禁。** 告示牌文字、旗帜图案、头颅皮肤等全部完成后才发布，不把这些细节留给后续版本。
7. **模型族拆分。** 模型数据按人形、动物、怪物、杂项四个模块维护，避免单个 spec 和单个数据文件无限膨胀。
8. **特殊渲染子系统。** 文本布局、物品模型和方块显示是独立模块；实体模型只引用它们，不直接实现。
9. **精确度验收。** 每个模型和变体记录 `reviewed`，由 AI 对照原版几何自检并抽样人工验收；覆盖率工具强制检查 reviewed 状态。
10. **全部特殊实体纳入门禁。** 物品、方块显示、文本、画等实体没有占位回退，必须实现对应 handler 才能发布。
11. **玩家不在范围内。** Litematica 明确排除玩家实体，因此不做玩家皮肤或玩家模型；手工构造的 `minecraft:player` 走未知实体回退。

## Open Questions

1. 精确几何需要逐实体手工转录；确认允许参考原版行为自行建模，不复制 Mojang 代码、不提交游戏资产。
2. 变体的 NBT 选择规则是否需要覆盖旧版本字段名（例如 1.20 与 1.21/26.x 的实体字段差异）？这会影响注册表的变体谓词设计。
3. 仅用合成 fixture 无法验证真实存档的坐标、变体和旋转语义；是否接受由维护者在本地用真实样本做发布前抽样验收？

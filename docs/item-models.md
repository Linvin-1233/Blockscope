# Item Models

`blockscope-item` 将物品栈解析为静态物品几何，供实体附件、物品展示框、`item_display`
和方块实体物品共用。模块输出以方块为单位的 `ModelQuad`；mesh 层负责世界坐标放置。

## API

```rust
let mut renderer = ItemRenderer::open(source)?;
renderer.prepare(&stack, data_version);
let snapshot = renderer.snapshot();
let mesh = snapshot.resolve(&stack, data_version, &ItemRenderContext::default());
```

- `ItemRenderer` 加载物品定义、模型和贴图。
- `ItemSnapshot` 不可变、`Send + Sync`、无 IO/无锁。
- `ItemMesh.quads` 已应用显示上下文变换。成功生成的内置特殊模型也直接输出 quad；
  `special` 非空表示仍有未解析描述符。
- `ItemRenderContext` 的默认值确定：`Fixed`、时间 0、主世界、无 local time、
  compass 0、未使用物品。

## Render Context and Transforms

`ItemRenderContext::for_stack(stack, display_context)` 从旧版
`Charged` / `ChargedProjectiles` 或归一化的 `minecraft:charged_projectiles`
派生弩的保存装填状态，包括烟花模型分支。使用/装填动画输入保持静态默认值。
物品附件使用该上下文，并提供 holder type。

物品显示变换按原版 `T * RX * RY * RZ * S * T(-0.5)` 组合：平移不参与旋转和缩放；
左手的 X 平移及 Y/Z 角度取反。该顺序不同于部件姿态的欧拉角组合。

## Item Stack

- 旧版 `id` / `Count` / `tag` 和 1.20.5+ `id` / `count` / `components` 都支持。
- `tag` 保留，同时归一化为现代组件访问器：damage、custom model data、
  dyed color、potion contents、firework explosion、trim、block state、
  charged projectiles、profile 和 map id。
- 1.21.4+ 优先使用 `minecraft:item_model` 组件查找 `assets/minecraft/items`，
  否则使用 item id。非 `minecraft:` namespace 回退并诊断。

## Definitions

数据版本 `< 4189`（1.20–1.21.3）：

- `models/item/<id>.json`
- `parent`、`textures`、`elements`、`display`、`gui_light`、`overrides`
- `builtin/generated` 和 `builtin/entity`
- `overrides` 选择最后一个所有 predicate 都满足的模型

数据版本 `>= 4189`（1.21.4+）：

- `items/<id>.json` 模型树
- `model`、`composite`、`select`、`range_dispatch`、`condition`、
  `special`、`empty`、`bundle/selected_item`
- `transformation`（26.1+）在 display transform 之后应用
- `tints` 按 tint index 应用

## Geometry

- `builtin/generated` 生成 1/16 厚的物品板：
  - `layer0..layer4`
  - 前后表面
  - 从 alpha 边界生成侧面，连续 run 合并
  - HD 贴图按像素缩放
  - 缺贴图使用灰色占位
- 方块物品使用共享的 cuboid 元素解析：
  - 元素旋转、face UV、tintindex
  - 清空 cullface，关闭 shade
  - 按贴图透明度选择 Opaque/Cutout/Translucent
- 显示上下文覆盖 none、第一/第三人称、head、gui、ground、fixed、on_shelf。
- 内部节点 transformation 与 composite/select/range/condition 变换按原版顺序组合。

## Tints

现代 tint source：

- `constant`、`dye`、`grass`、`potion`、`map_color`、`firework`、`team`、
  `custom_model_data`

旧版按 item id 的颜色规则：

- 皮革/狼甲使用 dyed color
- 药水/喷溅/滞留/tipped arrow 使用 potion 颜色
- firework star 使用 firework 颜色
- filled map 使用 map 默认色
- 草和树叶使用固定 plains 颜色

未知 tint 使用白色并计入诊断。potion/firework 颜色表是内置数据；自定义颜色优先。

## Special Models

特殊模型定义先解析为 `SpecialItemModel` 描述符，包含：

- `kind`
- `base` 模型（提供 display、gui light、particle）
- `options`
- display + transformation

已知 kind：banner、bed、bell、book、bundle/selected_item、chest、conduit、
copper_golem_statue、decorated_pot、end_cube、hanging_sign、head、player_head、
shield、shulker_box、standing_sign、trident。

`prepare` 尝试将可处理的描述符转换为内置几何，加载其贴图和组件，并在成功后注册
对应 handler。`resolve` 直接输出这些几何的变换后 quad，不要求下游再次生成。
未解析描述符保留在 `ItemMesh.special` 中，并计入 `missingSpecialHandlers`；
仅手动注册名称不会生成几何。

支持范围受 data version、模型选项、组件和资源可用性限制。`end_cube` 需要原版
投影多层 portal/gateway shader，当前 quad 材质契约不能表示该效果，因此产生诊断。
`bundle/selected_item` 依赖瞬态 GUI 选择状态，不根据保存栈推断。handler 覆盖扫描
不替代最终网格或视觉验证。

## Snapshot and Coverage

- `prepare` 递归加载模型树、override 分支和贴图。
- `snapshot` 克隆模型缓存、`TextureSet` 和诊断。
- `resolve` 只做选择、tint 和变换。

```powershell
cargo xtask item-coverage --jar <client.jar> --version 26.2
cargo xtask item-coverage --jar <client.jar> --version 26.2 --require-complete
```

覆盖报告包括 generated/cuboid/composite/special/empty/missing、unsupported
definition/property/tint/namespace、缺失贴图和缺失 special handler。旧版扫描
`models/item` 根模型，排除被 parent/override 引用的子模型。

### 26.2 结构扫描记录

一次本地 Fabric JAR 扫描记录了 1537 个 item、0 个 missing model、62 个未注册
special handler，以及 64 个缺失的 trim 变体贴图。该次 `--require-complete`
未通过。这是当时输入与注册状态的结果，不代表当前 handler 数量，也不构成完整
物品几何或视觉验收。

## Boundaries

- 不做实体/方块实体世界变换。
- 不实现附魔光效、耐久条或 GUI 动画；模型模块本身不生成数量堆叠，
  掉落物副本布局由 `entity-mesh` 实现（见 [Entity Mesh](entity-mesh.md#dropped-items)）。
- 不使用系统时钟或随机数。
- 不提交 Minecraft 资产；真实 jar 测试使用 `MINECRAFT_CLIENT_JAR`。

# Item Models

`ItemRenderContext::for_stack(stack, display_context)` derives saved crossbow
charge state from legacy `Charged` / `ChargedProjectiles` or normalized
`minecraft:charged_projectiles`, including the firework model branch. It leaves
use/charge animation inputs at their static defaults. Item attachments use this
context and supply their holder type.

Item display transforms follow vanilla `T * RX * RY * RZ * S * T(-0.5)`:
translation stays outside rotation/scale; left-hand X translation and Y/Z angles
are mirrored. This differs from part-pose Euler composition.

`blockscope-item` 把物品栈解析为静态物品几何，供实体附件、物品展示框、`item_display`
和方块实体物品共用。模块输出方块单位的 `ModelQuad`，世界放置留给 mesh 层。

## API

```rust
let mut renderer = ItemRenderer::open(source)?;
renderer.prepare(&stack, data_version);
let snapshot = renderer.snapshot();
let mesh = snapshot.resolve(&stack, data_version, &ItemRenderContext::default());
```

- `ItemRenderer` 加载物品定义、模型和贴图。
- `ItemSnapshot` 不可变、`Send + Sync`、无 IO/无锁。
- `ItemMesh.quads` 已应用显示上下文变换；`special` 非空时由后续 handler 生成几何。
- `ItemRenderContext` 的默认值确定：`Fixed`、时间 0、主世界、无 local time、
  compass 0、未使用物品。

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

`special` 只返回 `SpecialItemModel` 描述符：

- `kind`
- `base` 模型（提供 display、gui light、particle）
- `options`
- display + transformation

已知 kind：banner、bed、bell、book、bundle/selected_item、chest、conduit、
copper_golem_statue、decorated_pot、end_cube、hanging_sign、head、player_head、
shield、shulker_box、standing_sign、trident。

实际几何由后续模块注册；未注册 handler 会保留描述符并计入
`missingSpecialHandlers`。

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

当前 26.2 结构扫描：1537 个 item，0 个 missing model，62 个 special handler
未注册，另有 64 个 trim 变体贴图在本地 Fabric jar 中缺失。`--require-complete`
因此在 special handler 和 trim 贴图完成前保持红色。

## Boundaries

- 不做实体/方块实体世界变换。
- 不实现附魔光效、耐久条或 GUI 动画；模型模块本身不生成数量堆叠，
  掉落物副本布局由 `entity-mesh` 实现（见 [Entity Mesh](entity-mesh.md#dropped-items)）。
- 不使用系统时钟或随机数。
- 不提交 Minecraft 资产；真实 jar 测试使用 `MINECRAFT_CLIENT_JAR`。

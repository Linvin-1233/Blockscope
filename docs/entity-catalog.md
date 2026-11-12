# Entity Catalog

`blockscope-entity` 是实体渲染的注册表和模型数据层。它把 Scene IR 中的
`Entity` 解析为 `ResolvedEntity`，但不加载贴图、不生成 quad、不渲染。

## 数据文件

```text
crates/entity/data/versions.json
crates/entity/data/entities/humanoid.json
crates/entity/data/entities/animal.json
crates/entity/data/entities/monster.json
crates/entity/data/entities/misc.json
crates/entity/data/models/humanoid.json
crates/entity/data/models/animal.json
crates/entity/data/models/monster.json
crates/entity/data/models/misc.json
```

所有文件带 `schemaVersion`，字段使用 camelCase，未知字段会被拒绝。数据在编译期
通过 `include_str!` 嵌入，加载时做完整校验。

## Entity Type

```json
{
  "id": "minecraft:armor_stand",
  "versions": { "min": 3463, "max": null },
  "category": "misc",
  "dimensions": { "width": 0.5, "height": 1.975 },
  "defaultVariant": "default",
  "variants": [
    {
      "id": "default",
      "model": {
        "kind": "parts",
        "family": "armor_stand",
        "textures": ["entity/armorstand/wood"]
      },
      "reviewed": false,
      "sourceVersion": "1.20"
    }
  ]
}
```

- `versions.min` / `versions.max` 是 Minecraft data version，包含端点。
- 同一 id 可以有多个不重叠的版本范围，用于 26.x 模型变化。
- `defaultVariant` 必须存在、不能带 `when`，并且必须是变体列表的最后一项。
- 非默认变体必须带 `when`，否则永远不可达。

## Model Kinds

| Kind        | 描述                                              |
| ----------- | ------------------------------------------------- |
| `parts`     | 部件树 + box + UV                                  |
| `block`     | 从 NBT 读取方块状态，交给 block catalog            |
| `item`      | 从 NBT 读取物品栈，交给 item model 管线            |
| `painting`  | motive 贴图 + 尺寸                                 |
| `billboard` | 单面/十字面贴图                                    |
| `display`   | 方块/物品/文本展示实体 + transformation           |
| `special`   | 由代码 handler 实现的特殊模型                      |

## Model Family

```json
{
  "id": "armor_stand",
  "textureSize": [64, 64],
  "translation": [0, 0, 0],
  "parts": [
    {
      "name": "head",
      "pivot": [0, 19, 0],
      "boxes": [
        { "from": [-2, 19, -2], "to": [2, 25, 2], "uv": [0, 0] }
      ]
    }
  ],
  "pose": {
    "headPart": "head",
    "partBindings": [
      { "part": "head", "source": "Pose.Head" }
    ]
  },
  "reviewed": false,
  "sourceVersion": "1.20"
}
```

- 坐标单位是 1/16 方块；`pivot` 和 box 都在模型空间。
- `rotation` 是 XYZ 欧拉角，单位度。
- `texture` 是变体 `textures` 数组的下标。
- `PartsVariant.textureTints` 可为每个贴图槽覆盖 tint；长度不能超过 `textures`。
- `inflate` 必须非负；`mirror` 翻转 U。
- `visibleWhen` 使用与变体相同的谓词 DSL。
- `pose.partBindings` 从 NBT 读取三元素列表作为部件旋转；缺失时使用 `default`。
- `pose.visibilityBindings` 的 `missingVisible` 决定字段缺失时是否可见。

## Predicates

```json
{ "path": "Variant", "eq": 0 }
{ "path": "Profession", "in": ["minecraft:farmer", "minecraft:librarian"] }
{ "path": "IsBaby", "exists": true }
{ "all": [{ "path": "Sheared", "eq": false }, { "path": "Color", "eq": 0 }] }
{ "any": [ ... ] }
{ "not": { ... } }
```

- 路径支持 `Rotation[1]`、`Pose.Head`、`HandItems[0].id`。
- 数值按 `f64` 比较，字符串精确比较，Byte 的 0/1 可比较布尔值。
- 路径缺失时 `exists` 为 false，`eq`/`in` 不匹配。
- 变体按声明顺序匹配，第一个命中生效。

## Resolution

`EntityCatalog::resolve(entity, data_version)`：

1. 按 id 查找版本条目；选择包含 `data_version` 且 `min` 最大的条目。
2. 没有匹配范围时选择最近的较低版本，并设置 `version_fallback`。
3. 按顺序匹配变体；没有命中时使用默认变体并设置 `variant_fallback`。
4. 未知 id 使用通用盒模型，`known = false`。
5. `parts` 变体解析到模型族；其他 kind 只返回描述符。
6. 解析静态姿态：`Rotation`、部件绑定、可见性、缩放。

## Coverage

```powershell
cargo xtask entity-coverage
cargo xtask entity-coverage --require-complete
```

报告包含实体数、变体数、模型族数、reviewed 计数、未 reviewed 条目和缺失的
special handler。`--require-complete` 是发布门禁；开发期允许未完成条目。

## Model Authoring Checklist

每个模型和变体在标记 `reviewed: true` 前检查：

- [ ] 部件名、层级和 pivot 与原版一致。
- [ ] box 的 `from`/`to`、`inflate`、`mirror` 正确。
- [ ] UV 原点、贴图尺寸和贴图索引正确。
- [ ] 静态姿态、`Pose` 绑定、可见性和缩放正确。
- [ ] 变体谓词覆盖全部目标 NBT 字段。
- [ ] 贴图路径存在，且没有提交 Minecraft 资产。
- [ ] `sourceVersion` 记录模型来源版本。
- [ ] 至少一个代表样本通过人工或抽样视觉验收。

## Boundaries

- 不加载贴图、不生成网格、不做动画。
- 不静默回退未 reviewed 模型；发布门禁会失败。
- 不复制 Mojang 代码或资产；只记录几何事实和资源路径。

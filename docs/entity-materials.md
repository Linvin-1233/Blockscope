# Entity Materials

`blockscope-material` 的实体材质层根据 `ResolvedEntity` 解析贴图路径和 tint，
并生成供并行网格构建使用的 `EntitySnapshot`。该层负责资源加载、缓存和材质诊断，
不生成 quad 或执行渲染。

## API

```rust
let set = EntityMaterialSet::open(source)?;
let material = set.resolve(&entity, data_version);
let snapshot = set.snapshot(&scene);

let material = snapshot.resolve(&entity, data_version);
let textures = snapshot.textures();
```

- `EntityMaterialSet` 负责加载、缓存和诊断。
- `EntitySnapshot` 不可变、`Send + Sync`、无 IO、无锁。
- `ResolvedEntityMaterial` 包含 kind、贴图槽、fallback 颜色和 known 标记。

## Texture Slots

`parts` 变体的每个贴图槽对应 `PartsVariant.textures` 的下标：

```rust
pub struct EntityTexture {
    pub path: String,
    pub texture: Option<u16>,
    pub tint: Rgba,
    pub transparent: bool,
    pub missing: bool,
    pub optional: bool,
}
```

- `optional = true` 表示该槽在当前变体中按设计不存在；引用该槽的 box 不生成几何，
  也不计入缺失贴图。
- 普通槽加载失败时 `texture = None`、`missing = true`，mesh 使用 `fallback_color`。
- `transparent` 来自 `TextureSet::has_transparency`；模型 box 的显式 `layer`
  仍然优先。
- 实际贴图尺寸可以不同于模型 `textureSize`；UV 仍按模型尺寸解释。

## Per-texture Tints

`PartsVariant` 支持 `textureTints`：

```json
{
  "kind": "parts",
  "family": "sheep",
  "textures": ["entity/sheep/sheep", "entity/sheep/sheep_fur"],
  "textureTints": [null, { "kind": "dye", "path": "Color" }]
}
```

- `textureTints[i]` 覆盖变体级 `tint`。
- 数组可以短于 `textures`；缺失项回退到变体 `tint`，再回退到白色。
- `textureTints` 长于 `textures` 时 catalog 校验失败。

## Tints

| Kind | 来源 |
| ---- | ---- |
| `fixed` | `Rgba::from_hex`，支持 `RRGGBB` / `RRGGBBAA` |
| `dye` | NBT 数字 0–15 或颜色名 |
| `grass` | 固定 plains 草色 |
| `foliage` | 固定 plains 叶色 |
| `water` | 固定水色 |

`dye` 使用实体/羊毛颜色表（16 色）。缺失或非法 tint 回退白色，并计入
`invalid_tints`。

## Special Kinds

- `painting`：`Motive` 选择 motive 贴图和宽高；缺失时用 `defaultMotive`。
- `billboard`：单贴图、尺寸、layer 和 tint。
- `block` / `item` / `display` / `special`：只返回 kind，不加载实体贴图。

## Fallbacks

- 已知实体缺失贴图：中性灰 `9E9E9E`，计入 `missing_textures`。
- 未知实体：洋红，计入 `fallback_materials`。
- 缺失 painting motive：使用默认 motive。

## Diagnostics and Report

`EntityMaterialDiagnostics` 记录 resolved、textured、missing textures、invalid
tints 和 fallback materials。`EntityMaterialReport` 按 kind 统计场景实体。
CLI `materials --json` 另行输出 `renderReport` 和 `renderMaterials`，记录场景准备后的
实体诊断、合并纹理数量、缺失路径及有贴图/纯色 quad 数量。

## Snapshot

`snapshot(scene)` 遍历全部实体，按 `EntityMaterialKey` 去重并加载贴图，然后
克隆 `TextureSet`。贴图必须在克隆前加载完成，以保持 GPU atlas identity 有效。

## Boundaries

- 不在 mesh 阶段加载贴图。
- 不静默隐藏已知实体的缺失贴图。
- 不提交 Minecraft 资产。
- 不解析生物群系 colormap；草和树叶 tint 使用固定 plains 颜色。

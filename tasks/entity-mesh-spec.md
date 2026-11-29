# Spec: entity-mesh

**状态:** 已实现（精确模型和 special handler 待后续模块）  
**模块:** `entity-mesh`  
**能力图:** `tasks/entity-rendering-capability-map.md`  
**依赖:** `entity-data`, `entity-catalog`, `entity-materials`, `text-rendering`, `item-models`, `material`, `mesh`, `render`, `scene`, `nbt`  
**阻塞:** `entity-models-*`, `block-entity-models`, `entity-integration`

## Objective

把 `Scene` 中的实体从 `ResolvedEntity` 和材质快照转换为可渲染的 `MeshPage`/`Quad`，
并与方块 Mesh 合并，使实体真正进入 PNG、MP4/GIF、OBJ/PLY、manifest 和 CLI 输出：

- `parts`：任意部件层级、box、UV、mirror、inflate、透明层和静态姿态。
- `block`：`falling_block`、`block_display` 的方块模型。
- `item`：掉落物、物品展示框、装备/手持附件。
- `painting`：画布、背面和 motive 尺寸。
- `billboard`：始终面向相机的 sprite。
- `display`：`item_display`、`block_display`、`text_display` 的 transformation。
- `special`：handler 注册表；未注册 handler 使用确定占位盒。
- 世界变换、page 放置、渲染包围盒、统计、诊断和纹理合并。
- 为后续 `entity-models-*` 提供唯一、可测试的几何/姿态引擎。

本模块不定义具体实体模型数据；模型数据由 `entity-models-*` 按族维护。首发实现可以
使用现有的 seed family 和占位盒打通端到端渲染；精确模型仍由后续模块补齐，覆盖率门禁
保持红色。

## Scope

### In scope

- 新 crate `blockscope-entity-mesh`（`crates/entity-mesh`）。
- 实体模型 box 几何：vanilla box-unwrap UV、mirror、inflate、per-box layer、
  `visibleWhen`、多贴图槽。
- 部件层级、pivot、静态 rotation、pose bindings、隐藏部件、scale、head pitch。
- 世界变换：region origin、实体位置、`180 - yaw` 根旋转、模型 translation/scale。
- 七种 model kind 的 quad 生成。
- 附件：item / block / text 附着到部件，带 `TransformSpec`。
- `text_display` 的真实文本布局和 quad。
- `billboard` 和 display billboard 的相机朝向支持。
- 纹理合并：block/entity/item/text 快照合并为单一 `TextureSet`。
- page 分组、与方块 `Mesh` 合并、Mesh 统计、实体统计、渲染包围盒。
- CLI 的 `mesh` / `render` 路径接入；`serve`/`worker`/`animate` 由
  `entity-integration` 完成协议和缓存接线。
- 合成场景、OBJ/PLY golden、PNG golden、并发和本地 client jar 测试。

### Out of scope

- 具体实体/变体的精确模型数据和 review 状态（`entity-models-*`）。
- 方块实体的类型化几何和细节（`block-entity-models`、`block-entity-details`）。
- special item 的实际几何（箱子、旗帜、头颅、盾牌、三叉戟等）。
- 实体动画、粒子、阴影、发光、附魔光效、碰撞和 AI。
- 生物群系 colormap；tint 使用现有固定 plains 颜色。
- 玩家模型和皮肤（Litematica 排除玩家）。
- modded 实体注册表；未知 id 使用占位盒。
- `serve`/`worker` 协议字段、manifest schema、scene hash 版本、性能门禁
  （`entity-integration`）。

## Definitions

- **Entity space:** 模型单位，Y 向上，脚底 `y = 0`，`1` 单位 = `1/16` 方块。
- **World space:** region origin + 实体局部位置 + 模型变换后的方块单位坐标。
- **Page:** 16x16x16 的渲染批次，`MeshPage.origin` 是 i32 世界偏移；
  quad 的 page-local 坐标可以超出 `0..16`，渲染器不按 page 做空间裁剪。
- **Part transform:** `T_parent * T(pivot - parent_pivot) * R(rotation)`。
- **Billboard:** 在投影时按相机基向量重新定向的 quad。
- **Display transformation:** NBT `transformation` 的
  `translation` / `left_rotation` / `right_rotation` / `scale`。
- **Fixed billboard:** 使用实体自身 yaw/pitch，不依赖相机。
- **Camera billboard:** `vertical` / `horizontal` / `center`，依赖相机方向。

## Version Boundaries

- 实体解析使用 `region.data_version`；为 `0` 时回退
  `scene.metadata.minecraft_data_version`。
- 1.20–1.21.11 与 26.1–26.3 的实体 NBT 基础字段稳定；差异由 catalog 的
  version range 和变体谓词处理。
- `Display` 的 `billboard`、`transformation`、`text` 字段在目标窗口内语义一致。
- 旧版 `FallingBlock` 的 `BlockState` 字符串和 `block_display` 的
  `block_state` compound 都支持。
- `item_display` 的 `item_display` 上下文枚举在目标窗口内一致。

## Data Model

```rust
pub struct EntityMeshInputs<'a> {
    pub materials: Option<&'a MaterialSnapshot>,
    pub entities: &'a EntitySnapshot,
    pub items: Option<&'a ItemSnapshot>,
    pub text: Option<&'a TextSnapshot>,
    pub specials: &'a SpecialEntityRegistry,
}

pub fn build_entity_mesh(
    scene: &Scene,
    inputs: &EntityMeshInputs<'_>,
) -> Result<EntityMesh, EntityMeshError>;

pub struct EntityMesh {
    pub pages: Vec<MeshPage>,
    pub textures: TextureSet,
    pub statistics: EntityMeshStatistics,
    pub bounds: Bounds,
    pub diagnostics: Vec<EntityMeshDiagnostic>,
}

impl EntityMesh {
    /// Append entity pages to a block mesh and update page/quad/vertex/layer
    /// statistics. Texture ids already reference `self.textures`.
    pub fn append_to(&mut self, mesh: &mut Mesh);
}

pub struct EntityMeshStatistics {
    pub entities: u64,
    pub rendered: u64,
    pub unknown: u64,
    pub parts: u64,
    pub boxes: u64,
    pub quads: u64,
    pub vertices: u64,
    pub pages: u64,
    pub by_kind: EntityKindCounts,
    pub attachments: u64,
    pub special: u64,
    pub billboards: u64,
    pub missing_models: u64,
    pub missing_textures: u64,
    pub missing_special_handlers: u64,
    pub unsupported_displays: u64,
    pub malformed: u64,
}

pub struct EntityMeshDiagnostic {
    pub region: String,
    pub entity_id: String,
    pub variant_id: Option<String>,
    pub code: &'static str,
    pub message: String,
}
```

- `EntityMesh.textures` 是 **完整合并纹理集**：以 `materials.textures()` 为 base，
  依次追加 entity、item、text 纹理。方块 mesh 的纹理 ID 不变；实体/物品/文本
  quad 使用追加后的 offset。
- `pages` 按 page origin 排序；允许与方块 page 同 origin（合并时作为独立 page
  追加，避免重映射方块 page 的 float 索引）。
- `EntityMesh` 构建后不可变；`append_to` 只移动 page 并更新统计。

## Texture Merge

给 `TextureSet` 增加：

```rust
/// Append every texture in `other`; return the id offset.
pub fn append(&mut self, other: &TextureSet) -> u16;
```

- 复制 `Arc<Texture>`、透明度标记、字节计数和缺失统计；`identity` 重新生成。
- `lookup` 使用 `or_insert` 语义：base 已存在的路径保留 base ID；新路径映射到
  `offset + source_id`。
- `missing_paths` 去重后追加，保证诊断稳定。
- 合并顺序固定：material → entity → item → text。
- 如果 `materials` 为 `None`，base 为空；实体/物品/文本仍可独立提供纹理。
- 纹理 ID 超出 `u16` 时返回 `EntityMeshError`。

## Model Geometry

### Parts

```json
{
  "name": "head",
  "pivot": [0, 24, 0],
  "rotation": [0, 0, 0],
  "boxes": [
    {
      "from": [-4, 24, -4],
      "to": [4, 32, 4],
      "uv": [0, 0],
      "texture": 0,
      "inflate": 0,
      "mirror": false,
      "layer": "cutout"
    }
  ],
  "children": []
}
```

- `from`/`to` 为实体空间坐标，Y 向上；`inflate` 向六个方向扩张。
- `mirror` 在锁定 box 几何的前提下，对每个面的 U 做面内翻转。
- `texture` 选择 `ResolvedEntityMaterial.textures[index]`；越界回退
  `fallback_color` 并诊断。
- `layer` 优先；否则按贴图 alpha 选择：
  - 无 alpha < 255：`Opaque`
  - 有 alpha == 0 且无半透明：`Cutout`
  - 有任何 0 < alpha < 255：`Translucent`
  - 缺失贴图：`Opaque`
- `visible_when` 使用 catalog 的 `Predicate` 对实体 NBT 求值。
- `shade = true`，`cullface = None`，AO 固定 `[3, 3, 3, 3]`。

### Box UV

使用 vanilla box-unwrap 布局。给定 box 尺寸 `w = to.x - from.x`、
`h = to.y - from.y`、`d = to.z - from.z`，纹理原点 `(u, v)`：

```text
        d       w       d       w
    +-------+-------+-------+-------+
  d |       |  up   |       | down  |
    +-------+-------+-------+-------+
  h | west  | north | east  | south |
    +-------+-------+-------+-------+
```

- `u0 = u`, `u1 = u + d`, `u2 = u + d + w`,
  `u3 = u + d + w + d`, `u4 = u + d + w + d + w`。
- `v0 = v`, `v1 = v + d`, `v2 = v + d + h`。
- `down` 使用 `(u1, v0)..(u2, v1)`，`up` 使用 `(u2, v0)..(u3, v1)`，
  `west` 使用 `(u0, v1)..(u1, v2)`，`north` 使用 `(u1, v1)..(u2, v2)`，
  `east` 使用 `(u2, v1)..(u3, v2)`，`south` 使用 `(u3, v1)..(u4, v2)`。
- UV 归一化除以 `ModelFamily.texture_size`，不是实际 PNG 尺寸。
- 纹理 V 轴向下；实体空间 Y 向上，所以侧面的上下 UV 按面局部方向映射，
  不直接复用方块 face 的 `face_uv`。
- 实现必须用合成 64x64 纹理对每个面做 golden 断言，覆盖非立方体
  `w != h != d`、mirror、inflate 和 HD 纹理。

### Parts Pose

- 根部件 parent pivot 为 `[0, 0, 0]`。
- 每个部件：

```text
T_part = T_parent
       * translate(pivot - parent_pivot)
       * rotate_xyz(rotation)
```

- `rotate_xyz` 采用 Z-Y-X 组合顺序（等价于 `Rz * Ry * Rx`），角度为度。
- box 顶点先减去 `pivot`，再应用 `T_part`。
- `PoseRules.part_rotations[part]` 存在时替换该部件的静态 `rotation`。
- `PoseRules.hidden_parts` 隐藏部件及其所有子部件。
- `head_part` 额外绕 X 旋转 `-pitch` 度；根 yaw 已处理身体朝向。
- `PoseRules.scale` 与 `PartsVariant.scale` 相乘，作用于实体脚底原点。
- `ModelFamily.translation` 在 scale 之后以方块为单位应用。

### Root Transform

```text
T_root = translate(region.origin + entity.local_pos)
       * translate(family.translation)
       * scale(pose.scale)
       * rotate_y(180.0 - pose.yaw)
```

- 实体模型默认朝向 `-Z`；`180 - yaw` 与 vanilla living renderer 一致。
- `pose.yaw` 来自 `Rotation[0]` 或 catalog 的 `yaw_source`。
- `pose.pitch` 来自 `Rotation[1]` 或 `pitch_source`。
- 不使用动画时间、tick 或 walk animation；静态姿态只读取 NBT。

## Model Kinds

### `block`

- `falling_block`：
  - 解析 `BlockState` 字符串（`minecraft:oak_log[axis=y]`）或
    `Name` + `Properties`。
  - 方块模型先应用 `translate(-0.5, 0, -0.5)`，再应用实体根变换。
- `block_display`：
  - 解析 `block_state` compound。
  - 应用 display `transformation`，不加 `-0.5` 平移。
- 方块 quad 转换为实体 quad：清空 `cullface`，AO 固定 3，保留 `shade` 和
  `tint`；layer 使用 `quad.layer` 或 `ResolvedBlock.layer`。
- 方块状态未预加载时返回洋红未知方块并诊断。

### `item`

- 读取 `stack` 路径的 `ItemStack`；缺失或为空时跳过并诊断。
- 使用 `ItemSnapshot::resolve`，默认 `ItemDisplayContext::Ground`。
- 物品 quad 已含 display transform；实体根变换再应用。
- `special` 物品：保留 `ItemMesh.special` 描述符，计入
  `missing_special_handlers`，不生成几何。
- `item_frame` / `glow_item_frame`：
  - 先用内置 frame 盒模型占位，后续由 `entity-models-misc` 替换为精确模型。
  - 物品使用 `Fixed` 上下文，按 `ItemRotation * 45°` 绕 Z 旋转。
  - frame 本体朝向由 `Facing` 决定。

### `painting`

- 使用 material 的 motive 宽高；画布正面在 `z = +1/32`，背面在 `z = -1/32`。
- 背面纹理优先 `entity/painting/back`；缺失时使用 `fallback_color`。
- 正面纹理映射完整 motive。
- 朝向由 `Facing` 决定：
  - `0` 南，`1` 西，`2` 北，`3` 东。
- 位置是 painting 的最小角：按宽高居中到实体位置。

### `billboard`

- 读取 `texture`、`size`、`layer`、`tint`。
- 生成位于实体中心、宽高为 `size` 的 XY 平面 quad，法线 `+Z`。
- `Quad.billboard = Center`；投影时按相机 right/up 重新定向。
- 贴图缺失使用 `fallback_color`。

### `display`

`DisplayVariant` 的 `displayKind` 决定内容：

- `item_display`：
  - 读取 `item` 和 `item_display` 上下文。
  - 先绕 Y 旋转 180°，再应用 item display transform，再应用 NBT
    `transformation`。
- `block_display`：见 `block`。
- `text_display`：见 Text Display。

`transformation` 组合顺序：

```text
M = translate(translation)
  * left_rotation
  * right_rotation
  * scale(scale)
```

- 四元数为 `[x, y, z, w]`；长度为 0 时回退 identity。
- `billboard`：
  - `fixed`：使用实体 yaw/pitch，旋转 `rotate_y(-yaw) * rotate_x(pitch)`。
  - `vertical` / `horizontal` / `center`：对应 quad 使用
    `Quad.billboard` 的 `Vertical` / `Horizontal` / `Center`。
  - 未知字符串按 `fixed` 并诊断。
- `transformation` 缺失时 identity。

### `special`

```rust
pub struct SpecialEntityContext<'a> {
    pub entity: &'a Entity,
    pub resolved: &'a ResolvedEntity,
    pub material: &'a ResolvedEntityMaterial,
    pub data_version: i32,
}

pub trait SpecialEntityHandler: Send + Sync {
    fn build(&self, context: &SpecialEntityContext<'_>) -> Vec<ModelQuad>;
}

pub struct SpecialEntityRegistry {
    handlers: BTreeMap<String, Arc<dyn SpecialEntityHandler>>,
}
```

- `VariantModel::Special { handler, options }` 查找注册表。
- 已注册 handler 返回实体空间 quad，由 entity-mesh 应用根变换和纹理 offset。
- 未注册 handler：生成基于实体尺寸的洋红占位盒，计入
  `missing_special_handlers`；不 panic。
- 当前注册表为空；`leash_knot` 是已知缺口，发布门禁继续失败。

## Attachments

`PartsVariant.attachments` 在部件变换之后应用：

```text
T_attach = T_part
         * translate(transform.translation)
         * rotate_xyz(transform.rotation)
         * scale(transform.scale)
```

- `Attachment.when` 使用实体 NBT 求值。
- `kind = item`：
  - 从 `source` 读取 `ItemStack`；默认 `ItemDisplayContext::Fixed`。
  - `ItemSnapshot` 缺失时跳过并诊断。
  - special 物品只保留描述符并计入缺失 handler。
- `kind = block`：
  - 从 `source` 读取 block state，使用方块模型。
  - 方块模型以 `(-0.5, 0, -0.5)` 居中到 attachment 原点。
- `kind = text`：
  - 从 `source` 读取文本组件，使用 `TextSnapshot` 布局。
  - 文本以 0.025 比例、1 像素 = 1/40 方块放置。
- `TransformSpec.translation` 使用模型单位（1/16 方块）；rotation 为度；
  scale 为倍数。
- 附件 quad 的 `shade`：item/text 为 false，block 保持方块值。

## Text Display

`text_display` 读取：

- `text`：字符串或 JSON/compound 组件。
- `line_width`：默认 200。
- `alignment`：`left` / `center` / `right`。
- `text_opacity`：0–255 → 0.0–1.0。
- `background`：ARGB；`default_background` 为 true 时使用 `0x40000000`。
- `see_through`、`shadow`。

布局使用 `TextSnapshot::layout`，输出像素坐标（x 右，y 下，原点左上）。
文本空间到实体空间：

```text
x = (pixel_x + 1 - layout.width / 2) * 0.025
y = ((layout.height - 1) - pixel_y) * 0.025
z = 0
```

- 背景 quad 在 `z = -0.00025`，字形在 `z = 0`。
- 多行文本保持 9 像素行高。
- `TextSnapshot` 缺失或字体加载失败：跳过文本并诊断；不阻止实体其余几何。
- billboard 非 `fixed` 时，文本 quad 使用对应 `Quad.billboard`。

## Billboard Projection

给 `Quad` 增加：

```rust
pub enum BillboardMode {
    None,
    Vertical,
    Horizontal,
    Center,
}

pub struct Quad {
    // ...
    pub billboard: BillboardMode,
}
```

- `None` 保持现有行为；所有构造器默认 `None`。
- CPU 投影在相机空间重新定向：
  - `Center`：right = camera.right，up = camera.up。
  - `Vertical`：right = camera.right，up = world up；
    right 与 world up 退化时回退 `Center`。
  - `Horizontal`：right = world up × camera.forward，up = world up；
    退化时回退 `Center`。
- quad 的中心、宽高从原始四个顶点推导；UV、tint、layer、normal 不变。
- GPU 后端遇到任何 billboard quad 时回退 CPU，并在统计中记录
  `backendUsed = cpu`；不静默渲染错误方向。
- `Mesh` 提供 `has_billboards()` 扫描；`RenderOptions.render_bounds` 仍先生效。

## Mesh Placement and Bounds

- 实体 page origin 取实体世界位置的 `floor / 16 * 16`；越界诊断并跳过。
- 同一 page 的实体 quad 用 `BTreeMap` 聚合；实体 page 独立于方块 page。
- `append_to` 只追加 page，不合并 page 内部 float 表；方块 page 保持不变。
- `MeshStatistics` 更新：`pages`、`quads`、`vertices`、三种 layer 计数；
  `blocks_visited`/`blocks_rendered`/`unknown_blocks` 不变。
- `EntityMesh.bounds` 是 `scene.bounds` 与实体 quad AABB 的并集：
  - 实体内几何用 f64 计算，向外 `floor`/`ceil` 到 i64。
  - 无实体几何时等于 `scene.bounds`。
- `render` 使用 `RenderOptions.render_bounds`：
  - 新字段 `pub render_bounds: Option<Bounds>`，默认 `None`。
  - `Camera::new` 和 backend policy 使用该 bounds；`None` 时保持
    `scene.bounds`。
  - CLI 在 `prepare_scene` 后设置实体包围盒。

## CLI Integration

- `prepare_scene`：
  1. 收集场景实体的 block states，连同 palette 一起构建 `MaterialSnapshot`。
  2. 构建 `EntityMaterialSet` 并 snapshot。
  3. 收集实体物品栈并 `ItemRenderer::prepare`，然后 snapshot。
  4. 构建 `TextRenderer`；默认字体缺失时记录诊断并跳过文本。
  5. 构建方块 Mesh。
  6. 构建 `EntityMesh`，`append_to`，使用 `EntityMesh.textures` 作为渲染纹理集。
  7. `PreparedScene` 增加 `textures: Option<TextureSet>`、`entity_statistics`、
     `render_bounds`。
- `mesh` 命令：OBJ/PLY 自动包含实体 page。
- `render` 命令：使用合并纹理和 render bounds。
- 流式渲染：先构建实体 Mesh 和纹理，再流式输出方块 page，最后输出实体 page；
  `StreamingRenderer` 的纹理集使用合并结果。
- `serve`/`worker`/`animate` 的 DTO、缓存和协议字段由 `entity-integration` 接入；
  本模块只要求共享的 `prepare_scene` 路径正确。
- `materials` 报告增加实体材质计数；具体 CLI 输出在 `entity-integration`。

## Diagnostics

稳定 code：

| Code | 含义 |
| ---- | ---- |
| `ENTITY_MESH_LIMIT` | quad/vertex/page 超限 |
| `ENTITY_MESH_COORDINATE` | page origin 或实体坐标越界 |
| `ENTITY_MESH_MISSING_MODEL` | catalog 模型缺失 |
| `ENTITY_MESH_MISSING_TEXTURE` | 实体/附件贴图缺失 |
| `ENTITY_MESH_MISSING_SPECIAL` | special handler 未注册 |
| `ENTITY_MESH_MISSING_ITEM` | item snapshot 或物品栈缺失 |
| `ENTITY_MESH_MISSING_TEXT` | text snapshot/font 缺失 |
| `ENTITY_MESH_INVALID_DISPLAY` | display kind/billboard/transform 非法 |
| `ENTITY_MESH_INVALID_ATTACHMENT` | 附件源、类型或 transform 非法 |
| `ENTITY_MESH_UNKNOWN_ENTITY` | 未知实体，使用占位盒 |
| `ENTITY_MESH_TEXTURE_MERGE` | 纹理合并失败 |

- 单个实体错误只产生诊断，不中止整个场景。
- 错误信息必须包含 region、实体 id、variant id（如果可用）和实体索引。
- 诊断顺序固定：region 顺序、实体顺序、错误检测顺序。

## Limits

- `EntityMeshLimits`：

```rust
pub struct EntityMeshLimits {
    pub max_entities: usize,
    pub max_quads: usize,
    pub max_vertices: usize,
    pub max_pages: usize,
}
```

- 默认值与 `MeshLimits` 对齐；`max_entities` 默认 `1_000_000`。
- 超限返回 `EntityMeshError`，不产生部分 mesh。
- 单个 box 的 `inflate`、尺寸和 transform 必须 finite；非 finite 跳过并诊断。
- 单实体 quad 数超过 `max_quads` 时跳过该实体并诊断，避免一个坏实体耗尽预算。

## Snapshot and Concurrency

- `EntityMesh` 构建完成后不可变、`Send + Sync`。
- `build_entity_mesh` 只读快照；不加载文件、不读系统时钟、不使用随机数。
- 同一 scene + snapshots 多次构建必须字节级一致。
- 并发构建多个 `EntityMesh` 不得共享可变状态。
- 纹理合并只发生在构建阶段；渲染阶段不修改 `TextureSet`。

## Commands

```powershell
cargo build --workspace
cargo test -p blockscope-entity-mesh
cargo test -p blockscope-mesh
cargo test -p blockscope-render
cargo test -p blockscope-cli
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo xtask check
cargo xtask golden-update
```

## Project Structure

```text
crates/entity-mesh/Cargo.toml
crates/entity-mesh/src/lib.rs
crates/entity-mesh/src/error.rs
crates/entity-mesh/src/diagnostics.rs
crates/entity-mesh/src/transform.rs      matrix, quaternion, rotate_xyz
crates/entity-mesh/src/geometry.rs       box UV, mirror, inflate, quad emit
crates/entity-mesh/src/parts.rs          part hierarchy and pose
crates/entity-mesh/src/tint.rs           texture layer / alpha classification
crates/entity-mesh/src/block.rs          falling block, block display
crates/entity-mesh/src/item.rs           item entity, item frame, attachments
crates/entity-mesh/src/painting.rs       painting front/back
crates/entity-mesh/src/billboard.rs      billboard quads
crates/entity-mesh/src/display.rs        item/block/text display
crates/entity-mesh/src/text.rs           text display layout
crates/entity-mesh/src/attachment.rs     item/block/text attachments
crates/entity-mesh/src/special.rs        handler registry and fallback
crates/entity-mesh/src/texture.rs        TextureSet merge/remap
crates/entity-mesh/src/mesh.rs           page placement, stats, bounds
crates/entity-mesh/src/snapshot.rs       EntityMeshInputs / build
crates/entity-mesh/tests/*.rs
crates/material/src/texture.rs           TextureSet::append
crates/mesh/src/mesh.rs                  Quad.billboard, Mesh::has_billboards
crates/render/src/options.rs             RenderOptions.render_bounds
crates/render/src/camera.rs              effective bounds
crates/render/src/rasterizer/project.rs  billboard projection
crates/render/src/rasterizer.rs          GPU fallback for billboards
crates/cli/src/runtime.rs                prepare_scene integration
crates/cli/src/commands/mesh.rs          textured OBJ/PLY? (no change unless needed)
crates/cli/src/commands/render.rs        combined textures and bounds
```

## Code Style

- Rust 2024，`rustfmt`，4 空格；类型 PascalCase，函数/变量 snake_case。
- 单文件 <= 800 行；几何、姿态、display、text、texture 分文件。
- 顶点/变换使用 `f32` 模型坐标，page 偏移使用 `i64`/`f64` 避免精度丢失。
- `Quad` 字段直接构造时集中在一个 `emit` 模块，禁止在多个文件重复 packing。
- 未知数据是诊断 + 回退，不 panic；遍历顺序确定。
- 不复制 Mojang 代码或资产；UV/transform 语义用测试校准。

## Testing Strategy

- **Box UV:** 非立方体 box 的六面 UV、mirror、inflate、HD 纹理。
- **Parts:** pivot/rotation 层级、pose binding、隐藏部件、scale、head pitch。
- **Root:** `180 - yaw`、region origin、negative region size、模型 translation。
- **Block:** falling block、block display、legacy `Name`/`Properties`、缺失状态。
- **Item:** 掉落物 GROUND、item frame FIXED、rotation、item_display 180°。
- **Painting:** motive 尺寸、facing、正反面、缺失 back 纹理。
- **Billboard:** Center/Vertical/Horizontal 的 CPU 投影、GPU 回退。
- **Display:** item/block/text transformation 组合、fixed/billboard、非法字段。
- **Text:** 单行/多行/居中/背景/透明度/see-through、0.025 比例。
- **Attachments:** item/block/text、when、transform、缺失 snapshot。
- **Special:** 已注册/未注册 handler、占位盒、纹理 offset。
- **Texture merge:** 三组 offset、路径去重、缺失统计、u16 上限。
- **Mesh:** page 聚合、方块 page 不变、统计、bounds、极限。
- **Snapshot:** `Send + Sync`、无 IO、并发确定性。
- **Golden:** 合成实体 OBJ/PLY 顶点/UV 断言；PNG 覆盖 yaw/pitch。
- **Real jar:** `MINECRAFT_CLIENT_JAR` 存在时验证贴图和 26.2 实体模型。

## Boundaries

- **Always:** 失败有诊断；mesh 构建确定；snapshot 无 IO；不提交 Minecraft
  资产；更新 `tasks/todo.md`。
- **Ask first:** 新增 workspace crate；修改 `TextureSet`/`Quad`/`RenderOptions`
  API；添加依赖；调整覆盖率门禁；实现 special 几何。
- **Never:** 在 entity-mesh 做文件 IO；在渲染阶段加载贴图；读取系统时钟；
  随机选择模型/变体；静默丢弃整个实体；复制 Mojang 代码或资产。

## Success Criteria

- [ ] 新 crate `blockscope-entity-mesh` 构建并导出公共 API。
- [ ] `parts` 的 box UV、mirror、inflate、layer、pose 和根变换正确。
- [ ] `block`/`item`/`painting`/`billboard`/`display`/`special` 都有确定结果。
- [ ] `text_display` 渲染真实文本，包含背景、对齐和透明度。
- [ ] item/block/text 附件可用。
- [ ] 纹理合并后方块、实体、物品、文本 quad 共用同一 `TextureSet`。
- [ ] 实体 page 合并进方块 `Mesh`，统计和渲染包围盒正确。
- [ ] `render` 的相机覆盖实体；billboard 在 CPU 下始终面向相机。
- [ ] 未知实体、缺失模型/贴图/item/text/special 有诊断和回退。
- [ ] `EntityMesh` 无 IO、无锁、`Send + Sync`，并发构建确定。
- [ ] 合成 OBJ/PLY/PNG golden、`cargo xtask check` 通过。
- [ ] 人工评审 spec 后才进入实现。

## Open Questions

1. 是否按本 spec 实现 `Quad.billboard` 和 CPU 投影、GPU 回退？本 spec 建议实现，
   否则 `billboard` 和 `text_display` 的 `vertical`/`horizontal`/`center` 无法
   在任意视角正确显示。
2. 是否增加 `TextureSet::append` 和 `RenderOptions.render_bounds`？本 spec 建议
   增加；这是实体、物品、文本共用纹理集和相机覆盖实体的最小改动。
3. `Attachment` 是否先统一使用 `ItemDisplayContext::Fixed`，由模型数据的
   `TransformSpec` 调整位置？本 spec 建议先这样，避免改 catalog schema；如果后续
   发现手持物品的 display transform 无法用 `Fixed` 表达，再给 `Attachment` 增加
   `displayContext`。
4. `special` handler 的第一个实现是否只覆盖 `leash_knot`，其余 special 在
   `block-entity-models` / `block-entity-details` 注册？本 spec 建议是；覆盖率门禁
   在 handler 未注册前保持红色。
5. `painting` 是否先使用正反面 + 1/32 厚度，背面使用
   `entity/painting/back`，而不是完整的逐块侧面？本 spec 建议先这样，完整侧面由
   `entity-models-misc` 校准。
6. `text_display` 的文本原点是否按 vanilla 的
   `(1 - width/2, -(height-1), 0)` 后处理？本 spec 建议是，并用合成文本 golden
   校准。
7. 流式渲染是否接受“先输出方块 page，最后输出实体 page”？本 spec 建议接受；
   实体数量通常远小于方块 page，且渲染器不依赖 page 空间顺序。

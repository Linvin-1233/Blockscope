# Spec: entity-catalog

**状态:** 待评审  
**模块:** `entity-catalog`  
**能力图:** `tasks/entity-rendering-capability-map.md`  
**依赖:** `entity-data`（已完成）  
**阻塞:** `entity-materials`, `entity-mesh`, `entity-models-*`

## Objective

建立实体渲染的唯一数据源和解析入口：

- 覆盖 1.20–1.21.11 与 26.1–26.3 的全部原版实体 id 和变体。
- 用数据驱动的 JSON DSL 描述精确部件模型、贴图、tint、静态姿态、附件和特殊模型类型。
- 把 `Entity` IR 解析为后续材质/网格模块可直接消费的 `ResolvedEntity`。
- 提供 schema 校验、覆盖率报告和 reviewed 门禁，确保“100% 覆盖”可机器检查。
- 本模块只负责注册表、模型数据、变体选择和解析；不加载贴图、不生成网格、不渲染。

成功标准：任意受支持版本的 `Entity` 都能解析到确定的模型族、变体和尺寸；未知 id 有明确回退；覆盖率工具能列出所有未 reviewed 的实体/变体。

## Scope

### In scope

- 新 crate `blockscope-entity`。
- 实体注册表：id、版本范围、类别、尺寸、模型族、变体。
- 模型族：部件树、box、UV、贴图索引、inflate、mirror、layer、可见性。
- 变体 DSL：NBT 谓词、贴图、tint、缩放、姿态、附件、模型族覆盖。
- 特殊模型类型描述：`parts`、`block`、`item`、`painting`、`billboard`、`display`、`special`。
- 静态姿态绑定：`Rotation`、盔甲架 `Pose`、可见性/缩放字段。
- `EntityCatalog::builtin()` 和 `resolve(entity, data_version)`。
- 覆盖率报告、schema 校验、reviewed 门禁。
- 合成测试和模型数据校验工具。

### Out of scope

- 贴图加载、tint 计算、资源包查找（`entity-materials`）。
- 部件转 quad、世界变换、bounds、mesh 合并（`entity-mesh`）。
- 物品模型、文本布局、方块显示的实现（对应共享模块）。
- 实体动画和动态姿态。
- 具体实体族的模型数据（`entity-models-*`）；本 spec 只定义格式和校验。

## Definitions

### Model kinds

| Kind        | 责任                                                                 | 执行方                   |
| ----------- | -------------------------------------------------------------------- | ------------------------ |
| `parts`     | 部件树 + box 的精确模型                                               | `entity-mesh`            |
| `block`     | 从 NBT 读取方块状态并渲染方块                                         | `entity-mesh` + block catalog |
| `item`      | 从 NBT 读取物品栈并渲染物品                                           | `item-models`            |
| `painting`  | 画 motive 的平面贴图 + 尺寸                                           | `entity-mesh`            |
| `billboard` | 单面/十字面贴图，如经验球、火球                                        | `entity-mesh`            |
| `display`   | 方块/物品/文本展示实体 + transformation                               | `item-models` / `text-rendering` / block catalog |
| `special`   | 由代码 handler 实现的特殊模型（例如拴绳结）                           | 对应 handler              |

`parts` 是唯一由 `entity-catalog` 完整描述几何的 kind；其他 kind 只描述选择规则、NBT 路径和变换，实际渲染由共享模块完成。

### Registry and model family

- **Entity type:** 一个 `minecraft:*` id 在某个版本范围内的条目：类别、尺寸、变体列表、默认变体。
- **Model family:** 可复用的几何/特殊模型定义，例如 `horse`, `horse_baby`, `armor_stand`。
- **Variant:** 在实体类型内按 NBT 谓词选择的模型、贴图、tint、缩放、姿态和附件。
- **Resolved entity:** `Entity` + 数据版本解析后的不可变结果，包含所有渲染所需引用。

## Data Model

```rust
pub struct EntityCatalog {
    // BTreeMap for deterministic lookup; Arc for cheap clones.
}

impl EntityCatalog {
    pub fn builtin() -> Result<&'static Self, EntityCatalogError>;
    pub fn resolve(&self, entity: &Entity, data_version: i32) -> ResolvedEntity;
    pub fn entity_types(&self) -> impl Iterator<Item = &EntityType>;
    pub fn coverage(&self) -> CoverageReport;
}

pub struct EntityType {
    pub id: String,
    pub versions: VersionRange,       // min/max data version, inclusive
    pub category: EntityCategory,
    pub dimensions: EntityDimensions, // width/height in blocks
    pub default_variant: String,
    pub variants: Vec<Arc<EntityVariant>>,
}

pub struct EntityVariant {
    pub id: String,
    pub when: Option<Predicate>,
    pub model: VariantModel,          // kind-specific descriptor
    pub reviewed: bool,
    pub source_version: String,
    pub notes: Option<String>,
}

pub enum VariantModel {
    Parts(PartsVariant),
    Block(BlockVariant),
    Item(ItemVariant),
    Painting(PaintingVariant),
    Billboard(BillboardVariant),
    Display(DisplayVariant),
    Special(SpecialVariant),
}

pub struct ModelFamily {
    pub id: String,
    pub texture_size: [u32; 2],
    pub translation: [f32; 3],
    pub parts: Vec<ModelPart>,
    pub pose: PoseRules,
    pub reviewed: bool,
    pub source_version: String,
}

pub struct ModelPart {
    pub name: String,
    pub pivot: [f32; 3],
    pub rotation: [f32; 3],           // XYZ Euler degrees
    pub children: Vec<ModelPart>,
    pub boxes: Vec<ModelBox>,
    pub visible_when: Option<Predicate>,
}

pub struct ModelBox {
    pub from: [f32; 3],
    pub to: [f32; 3],
    pub uv: [f32; 2],
    pub texture: usize,               // index into variant textures
    pub inflate: f32,
    pub mirror: bool,
    pub layer: Option<RenderLayer>,
    pub visible_when: Option<Predicate>,
}

pub struct PoseRules {
    pub head_part: Option<String>,
    pub yaw_source: NbtPath,          // default "Rotation[0]"
    pub pitch_source: NbtPath,        // default "Rotation[1]"
    pub part_bindings: Vec<PartBinding>,
    pub visibility_bindings: Vec<VisibilityBinding>,
    pub scale_bindings: Vec<ScaleBinding>,
}

pub struct ResolvedEntity {
    pub entity_type: Arc<EntityType>,
    pub variant: Arc<EntityVariant>,
    pub model: ResolvedModel,
    pub dimensions: EntityDimensions,
    pub known: bool,
    pub variant_fallback: bool,
}
```

### JSON schema

注册表和模型数据使用版本化 JSON，`deny_unknown_fields`，编译期通过 `include_str!` 嵌入：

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

示例实体条目：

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
      "model": { "kind": "parts", "family": "armor_stand" },
      "textures": ["entity/armorstand/wood"],
      "pose": { "headPart": "head" },
      "reviewed": true,
      "sourceVersion": "1.20"
    },
    {
      "id": "small",
      "when": { "path": "Small", "eq": true },
      "model": { "kind": "parts", "family": "armor_stand_small" },
      "textures": ["entity/armorstand/wood"],
      "reviewed": true,
      "sourceVersion": "1.20"
    }
  ]
}
```

### NBT paths and predicates

`NbtPath` 支持顶层键、点分 compound 和列表下标：

```text
Rotation[1]
Pose.Head
HandItems[0]
Item.id
```

`Predicate` 支持：

```json
{ "path": "Variant", "eq": 0 }
{ "path": "Profession", "in": ["minecraft:farmer", "minecraft:librarian"] }
{ "path": "IsBaby", "exists": true }
{ "all": [ { "path": "Sheared", "eq": false }, { "path": "Color", "eq": 0 } ] }
{ "any": [ ... ] }
{ "not": { ... } }
```

规则：

- 数值按 `f64` 比较；字符串精确比较；Byte 的 `0/1` 可比较布尔值。
- 路径不存在时 `exists` 为 false，`eq` 不匹配。
- 变体按声明顺序匹配，第一个命中生效；没有命中时使用 `defaultVariant` 并设置 `variant_fallback = true`。
- 同一实体类型内变体 id 唯一；`defaultVariant` 必须存在且 `when` 为空。

### Version ranges

- `data/versions.json` 记录 1.20–1.21.11 与 26.1–26.3 的版本标签和 data version。
- 同一实体 id 可以有多条不重叠的 `VersionRange`，用于 26.x 模型变化；解析时选择包含 `data_version` 且 `min` 最大的条目。
- 版本范围重叠且指向不同模型时，schema 校验失败。

### Tint, textures, and layers

- `textures` 是 `assets/minecraft/textures/` 下的相对路径，不带 `.png`。
- `tint` 支持 `none`、`fixed`（RGBA hex）、`dye`（从 NBT 颜色字段读取）、`grass`、`foliage`、`water`。
- `layer` 为空时由贴图 alpha 决定；显式 `opaque`/`cutout`/`translucent` 覆盖。
- 多贴图部件通过 `texture` 索引引用；缺失索引 schema 校验失败。

### Attachments

装备、展示物品和展示方块用 `Attachment` 描述：

```json
{
  "part": "right_hand",
  "kind": "item",
  "source": "HandItems[0]",
  "when": { "path": "ShowArms", "eq": true }
}
```

`Attachment` 由 catalog 解析为 `ResolvedAttachment`；实际物品/方块/文本建模由 `item-models`、block catalog 和 `text-rendering` 完成。附件只描述“挂在哪里、从哪个 NBT 读、何时显示”。

### Coverage and review

- 每个实体类型、变体、模型族都有 `reviewed` 和 `source_version`。
- `cargo xtask entity-coverage` 输出：
  - 实体 id 数、变体数、模型族数；
  - 未 reviewed 的条目；
  - 未知 model family / texture index / handler；
  - 按类别和版本的覆盖矩阵。
- `cargo xtask entity-coverage --require-complete` 在存在未 reviewed 条目或未实现 handler 时失败。
- `cargo test -p blockscope-entity` 只做结构校验，不要求 100% reviewed，允许开发中分批提交。
- reviewed 验收采用 AI 自检 + 维护者抽样：几何单位、pivot、UV、贴图尺寸、部件名、静态姿态、变体和贴图路径逐项检查。

## Resolution Rules

1. 用 `data_version` 选择实体类型条目；无匹配条目时使用最近的较低版本条目，并产生 `version_fallback`。
2. 遍历变体，第一个 `when` 匹配或 `when` 为空的条目生效。
3. 没有变体匹配时使用 `defaultVariant`，设置 `variant_fallback`。
4. 未知 id 使用 `fallback` 实体类型：默认尺寸 `0.6 x 1.8`、`reviewed = false`、`known = false`，由 `entity-mesh` 产出 `UNKNOWN_ENTITY` 诊断。
5. `parts` 变体解析为 `ResolvedModel::Parts`；其他 kind 解析为对应 descriptor，不在此模块生成几何。
6. 解析结果是纯数据引用，`Arc` 克隆；catalog 必须 `Send + Sync`。

## Commands

```powershell
cargo build --workspace
cargo test -p blockscope-entity
cargo test -p blockscope-entity --test coverage
cargo xtask entity-coverage
cargo xtask entity-coverage --require-complete
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo xtask check
```

## Project Structure

```text
crates/entity/Cargo.toml
crates/entity/src/lib.rs
crates/entity/src/catalog.rs
crates/entity/src/entity_type.rs
crates/entity/src/model.rs
crates/entity/src/variant.rs
crates/entity/src/predicate.rs
crates/entity/src/path.rs
crates/entity/src/pose.rs
crates/entity/src/attachment.rs
crates/entity/src/coverage.rs
crates/entity/src/error.rs
crates/entity/data/versions.json
crates/entity/data/entities/*.json
crates/entity/data/models/*.json
crates/entity/tests/*.rs
xtask/src/tasks.rs
```

## Code Style

- Rust 2024，`rustfmt`，4 空格；类型 PascalCase，函数/字段 snake_case。
- JSON 使用 camelCase，`serde(rename_all = "camelCase")`，未知字段拒绝。
- 数据文件按实体族拆分，单文件保持在 800 行以内。
- 解析错误使用稳定 `EntityCatalogErrorCode`，不 panic。
- 模型数据不包含 Minecraft 资产，只包含路径和几何事实。

## Testing Strategy

- **Schema 测试:** 所有 JSON 可解析；重复 id、重复变体、空部件、循环部件树、越界 UV、无效贴图索引、未知字段全部失败。
- **谓词测试:** 数值/字符串/布尔、缺失路径、`all`/`any`/`not`/`in`/`exists`。
- **路径测试:** 顶层、点分、列表下标、越界下标、缺失 compound。
- **解析测试:** 默认变体、变体顺序、版本范围选择、未知 id 回退、variant fallback。
- **覆盖率测试:** 合成 catalog 的计数、未 reviewed 条目、重复版本范围。
- **模型族测试:** 代表性实体（armor stand、horse、villager、painting、item frame、block display、text display）解析到预期 kind 和 descriptor。
- **数据校验:** 所有模型 family 引用存在；所有 box 的 from <= to；texture size 合法；UV 在贴图范围内（允许镜像/inflate）。
- **可选真实资产测试:** 提供 client jar 时检查所有 texture 路径是否存在，标记 ignored otherwise。

## Boundaries

- **Always:** 确定性解析；未知字段/引用立即失败；每个实体/变体有 reviewed 标记；不提交 Minecraft 资产；更新 `tasks/todo.md`。
- **Ask first:** 新增 workspace crate；新增模型 kind；改变 JSON schema 版本；改变版本窗口；引入新依赖。
- **Never:** 在 catalog 中加载贴图或生成 quad；静默回退未 reviewed 模型；复制 Mojang 代码；把真实 `.litematic` 或资产提交到仓库。

## Success Criteria

- [ ] `blockscope-entity` crate 编译并通过 schema/谓词/解析测试。
- [ ] 注册表覆盖 1.20–1.21.11 与 26.1–26.3 的全部目标实体 id 和变体（允许分批 reviewed）。
- [ ] `EntityCatalog::resolve` 对每个注册表条目返回确定结果，未知 id 有回退。
- [ ] `entity-coverage` 能列出未 reviewed 条目和未知 handler。
- [ ] 代表性实体解析测试覆盖所有 model kind。
- [ ] `cargo xtask check` 通过。
- [ ] 人工评审 spec 后才进入实现。

## Open Questions

1. `data/versions.json` 的 26.x data version 值需要从官方版本清单核对；是否允许在实现时用脚本生成并人工复核？
2. 特殊 kind 的 handler id 如何注册到覆盖率工具？提议由 `entity-mesh` 提供 `HandlerSet`，覆盖率测试在集成阶段检查。
3. 物品模型是否需要在 catalog 中记录默认回退路径（例如缺失物品的紫黑格）？提议需要，避免渲染阶段再猜。
4. 26.x 模型变化是否要求同一实体在 1.20/1.21 与 26.x 使用不同模型族？提议是，版本范围必须显式拆分。

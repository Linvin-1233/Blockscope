# Spec: entity-materials

**状态:** 待评审  
**模块:** `entity-materials`  
**能力图:** `tasks/entity-rendering-capability-map.md`  
**依赖:** `entity-catalog`（已实现）  
**阻塞:** `entity-mesh`

## Objective

把 `ResolvedEntity` 的贴图路径、变体、tint 和特殊材质需求解析为可并行使用的
不可变材质快照：

- 一次加载实体贴图到现有 `TextureSet`，供 `entity-mesh` 和渲染器共享。
- 支持多贴图部件、每贴图 tint、缺失贴图回退和透明层判定。
- 覆盖 `parts`、`painting`、`billboard` 的实体贴图；`block`、
  `item`、`display`、`special` 只返回 kind，由对应子系统处理。
- 提供 `EntitySnapshot`，在 mesh 阶段无锁、无 IO、可 `Send + Sync`。
- 提供实体材质报告和缺失贴图诊断。

本模块不生成 quad、不做模型变换、不渲染。

## Scope

### In scope

- `blockscope-material` 新增实体材质模块。
- `EntityMaterialSet`、`EntitySnapshot`、`ResolvedEntityMaterial`。
- 贴图路径解析、`TextureSet` 加载、缺失回退、透明检测。
- tint：fixed、dye、grass、foliage、water。
- 多贴图索引和每贴图 tint。
- painting motive 选择和 billboard 尺寸。
- `Scene` 级快照构建和材质报告。

### Out of scope

- 实体模型/部件几何（`entity-mesh`）。
- 物品模型和装备附件（`item-models`）。
- 文本布局（`text-rendering`）。
- 方块显示和特殊 handler 的实际渲染（`entity-mesh`）。
- 生物群系 colormap；tint 使用固定 plains 颜色。

## Required entity-catalog delta

当前 `PartsVariant` 只有一个变体级 `tint`，无法正确表达“羊身体用原贴图、羊毛
用染料 tint”或“狼身体不 tint、项圈 tint”。本模块需要：

- `PartsVariant` 新增可选 `textureTints: [Tint | null]`，长度必须等于
  `textures`；缺失项回退到变体级 `tint`，再回退到白色。
- `Tint::Fixed` 的颜色在 catalog 加载时用 `Rgba::from_hex` 校验。
- 该 delta 由 `entity-materials` 的实现计划包含，并更新
  `entity-catalog-spec.md` 与数据校验。

## Definitions

- **Entity material:** 一个实体变体解析后的贴图槽、tint、透明信息和 kind。
- **Texture slot:** `PartsVariant.textures` 的下标；模型 box 的 `texture` 引用它。
- **Fallback:** 贴图缺失时使用的纯色；已知实体用中性灰，未知实体用洋红。
- **Snapshot:** 预加载所有实体贴图后的不可变材质集合。

## Data Model

```rust
pub struct EntityMaterialSet {
    catalog: &'static EntityCatalog,
    source: AssetSource,
    textures: RefCell<TextureSet>,
    resolved: RefCell<HashMap<EntityMaterialKey, Arc<ResolvedEntityMaterial>>>,
    diagnostics: RefCell<EntityMaterialDiagnostics>,
}

impl EntityMaterialSet {
    pub fn open(source: AssetSource) -> Result<Self, MaterialError>;
    pub fn resolve(
        &self,
        entity: &Entity,
        data_version: i32,
    ) -> Arc<ResolvedEntityMaterial>;
    pub fn snapshot(&self, scene: &Scene) -> EntitySnapshot;
    pub fn textures(&self) -> std::cell::Ref<'_, TextureSet>;
    pub fn diagnostics(&self) -> EntityMaterialDiagnostics;
}
```

```rust
pub struct EntitySnapshot {
    catalog: &'static EntityCatalog,
    resolved: HashMap<EntityMaterialKey, Arc<ResolvedEntityMaterial>>,
    textures: TextureSet,
    diagnostics: EntityMaterialDiagnostics,
}

impl EntitySnapshot {
    pub fn resolve(
        &self,
        entity: &Entity,
        data_version: i32,
    ) -> Option<Arc<ResolvedEntityMaterial>>;
    pub fn textures(&self) -> &TextureSet;
    pub fn diagnostics(&self) -> &EntityMaterialDiagnostics;
}
```

```rust
#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedEntityMaterial {
    pub entity_id: String,
    pub variant_id: String,
    pub kind: EntityMaterialKind,
    pub textures: Vec<EntityTexture>,
    pub fallback_color: Rgba,
    pub known: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum EntityMaterialKind {
    Parts,
    Painting { width: u32, height: u32 },
    Billboard { width: f32, height: f32 },
    Block,
    Item,
    Display,
    Special,
}

#[derive(Debug, Clone, PartialEq)]
pub struct EntityTexture {
    pub path: String,
    pub texture: Option<u16>,
    pub tint: Rgba,
    pub transparent: bool,
    pub missing: bool,
}
```

`EntityMaterialKey` 是实体 id、变体 id 和解析后的 tint/motive/skin 选择的稳定
组合；用于 snapshot 内复用相同材质。公开一个 `key_for(...)` 辅助函数供
`entity-mesh` 查询。

## Texture Resolution

| Kind        | 贴图来源                                                                 |
| ----------- | ------------------------------------------------------------------------ |
| `parts`     | `PartsVariant.textures`，逐槽加载并应用 `textureTints`/变体 tint          |
| `painting`  | `PaintingVariant.motives[motive]`，motive 从 NBT 读取，缺失用默认 motive |
| `billboard` | `BillboardVariant.texture`                                               |
| `block`     | 不加载实体贴图；返回 `Block` kind                                         |
| `item`      | 不加载实体贴图；返回 `Item` kind                                          |
| `display`   | 不加载实体贴图；返回 `Display` kind                                       |
| `special`   | 不加载实体贴图；返回 `Special` kind                                       |

规则：

- 路径是 `assets/minecraft/textures/<path>.png` 的相对路径，不带 `.png`。
- `TextureSet::load` 已处理命名空间、`.mcmeta` 首帧、尺寸/字节限制和缓存。
- 每个槽保存 `Option<u16>`；缺失时 `missing = true`，mesh 使用
  `fallback_color` 而不是贴图。
- `transparent` 来自 `TextureSet::has_transparency`；模型 box 的显式 `layer`
  优先，否则透明贴图默认 `Cutout`。
- 贴图实际尺寸可以与模型 `textureSize` 不同；UV 仍按模型尺寸解释。
- 相同路径只加载一次；`TextureSet` 的 identity 会在新增贴图后变化。

### Painting

- 从 `PaintingVariant.motive` 路径读取字符串；去掉 `minecraft:` 前缀。
- motive 不存在或缺失时使用 `defaultMotive`，并计入 fallback 诊断。
- 返回 `Painting { width, height }` 和对应贴图槽。

### Billboard

- 加载单张贴图，返回 `Billboard { width, height }`。
- `layer` 和 `tint` 从 `BillboardVariant` 读取。

## Tint

```rust
pub enum Tint {
    Fixed { color: String },
    Dye { path: NbtPath },
    Grass,
    Foliage,
    Water,
}
```

- `Fixed`：`Rgba::from_hex`，支持 `RRGGBB` / `RRGGBBAA`，catalog 加载时校验。
- `Dye`：从 NBT 读取 0–15 的数字或颜色名；使用实体/羊毛颜色表。
- `Grass` / `Foliage` / `Water`：与方块 tint 相同的固定 plains 颜色。
- 缺失 tint、未知 dye 名称或非法值：白色 + `invalid_tints` 计数，不失败。
- 每个贴图槽的最终 tint = `textureTints[i]` 或变体 `tint` 或白色。

### Dye colors

使用 Minecraft `DyeColor` 的实体/羊毛颜色：

| 值 | 名称 | RGB |
| -- | ---- | --- |
| 0  | white | `E9ECEC` |
| 1  | orange | `F07613` |
| 2  | magenta | `BD44B3` |
| 3  | light_blue | `3AAFD9` |
| 4  | yellow | `F8C627` |
| 5  | lime | `70B919` |
| 6  | pink | `ED8DAC` |
| 7  | gray | `3E4447` |
| 8  | light_gray | `8E8E86` |
| 9  | cyan | `158991` |
| 10 | purple | `792AAC` |
| 11 | blue | `35399D` |
| 12 | brown | `724728` |
| 13 | green | `546D1B` |
| 14 | red | `A12722` |
| 15 | black | `141519` |

## Fallbacks and Diagnostics

```rust
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EntityMaterialDiagnostics {
    pub resolved: u64,
    pub textured: u64,
    pub missing_textures: u64,
    pub invalid_tints: u64,
    pub fallback_materials: u64,
}
```

- 已知实体缺失贴图：中性灰 `9E9E9E`，`missing_textures += 1`。
- 未知实体：洋红 `MAGENTA`，`fallback_materials += 1`。
- 缺失 painting motive：使用默认 motive，`missing_textures` 只在贴图本身缺失时增加。
- 诊断是材质报告，不写入 Scene 诊断。

## Snapshot

`EntityMaterialSet::snapshot(scene)`：

1. 遍历 `scene.regions[*].entities`。
2. 对每个实体调用 `EntityCatalog::resolve(entity, data_version)`。
3. 计算 `EntityMaterialKey`；相同 key 只解析一次。
4. 加载所有需要的实体贴图。
5. 克隆 `TextureSet` 和诊断，构建不可变 `EntitySnapshot`。

`EntitySnapshot` 必须 `Send + Sync`，`resolve` 不进行 IO 或加锁。快照未包含的
实体返回 `None`，由 mesh 阶段使用 fallback；正常流程中快照覆盖整个 Scene。

## Material Report

```rust
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EntityMaterialReport {
    pub total_entities: u64,
    pub parts: u64,
    pub painting: u64,
    pub billboard: u64,
    pub block: u64,
    pub item: u64,
    pub display: u64,
    pub special: u64,
    pub textured: u64,
    pub missing_textures: u64,
    pub fallback_materials: u64,
}
```

`EntityMaterialSet::report(scene)` 生成报告。CLI `materials` 的实体部分留到
`entity-integration`。

## Commands

```powershell
cargo build --workspace
cargo test -p blockscope-material
cargo test -p blockscope-entity
cargo xtask entity-coverage
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo xtask check
```

## Project Structure

```text
crates/material/src/entity/mod.rs
crates/material/src/entity/catalog.rs
crates/material/src/entity/tint.rs
crates/material/src/entity/painting.rs
crates/material/src/entity/report.rs
crates/material/src/entity/tests.rs
crates/entity/src/variant.rs          textureTints delta
crates/entity/data/models/*.json      textureTints seed data
docs/entity-materials.md
```

## Code Style

- 沿用 `material` crate 的 `RefCell` 可变集合 + 不可变 snapshot 模式。
- tint 常量集中在 `entity/tint.rs`，不在解析路径里散落。
- 贴图路径只保存相对路径；不拼接 `assets/` 前缀。
- 缺失贴图是诊断而不是错误；只有非法 fixed tint 在 catalog 校验期失败。
- 文件保持在 800 行以内，按 tint/painting/report 拆分。

## Testing Strategy

- **Texture slots:** 多贴图 `parts` 变体解析到正确 ID、tint、透明标志。
- **Per-texture tint:** 身体无 tint、羊毛/项圈 dye tint 的合成测试。
- **Dye table:** 16 个数字和名称，未知值回退白色并计数。
- **Missing textures:** 已知实体中性灰、未知实体洋红、诊断计数。
- **Painting:** motive 命中、缺失回退默认、尺寸正确。
- **Billboard:** 单贴图、尺寸、layer/tint。
- **Non-texture kinds:** block/item/display/special 返回正确 kind 且无贴图槽。
- **Snapshot:** 相同 key 只解析一次；`TextureSet` 包含所有贴图；`Send + Sync`。
- **Synthetic assets:** 使用测试 PNG（不提交 Minecraft 资产）覆盖 alpha 和缺失路径。
- **Concurrency:** 多线程从同一 `EntitySnapshot` 解析材质。

## Boundaries

- **Always:** 缺失贴图有诊断；snapshot 不可变；不提交 Minecraft 资产；更新 `tasks/todo.md`。
- **Ask first:** 修改 `entity-catalog` schema（`textureTints`）；改变 dye 颜色表；改变 fallback 颜色；新增 CLI 报告字段。
- **Never:** 在 `entity-materials` 生成 quad；从 mesh 阶段加载贴图；静默使用洋红掩盖已知实体缺失贴图；复制 Mojang 代码或资产。

## Success Criteria

- [ ] `entity-catalog` 支持 `textureTints` 并通过 schema 校验。
- [ ] `EntityMaterialSet` 能解析所有 seed 实体和 8 种 kind。
- [ ] 多贴图、per-texture tint、缺失回退、透明检测正确。
- [ ] `EntitySnapshot` 无 IO、无锁、`Send + Sync`。
- [ ] 合成资产测试覆盖 painting、billboard 和缺失路径。
- [ ] 材质报告计数正确。
- [ ] `cargo xtask check` 通过。
- [ ] 人工评审 spec 后才进入实现。

## Open Questions

1. `textureTints` 是否按提议添加到 `PartsVariant`？这是实现 sheep/wolf 等 per-texture tint 的最小改动。
2. Dye 颜色使用实体/羊毛表还是 dye 文本色表？本 spec 提议羊毛表，以匹配羊和狼项圈。
3. 已知实体缺失贴图的回退色用中性灰 `9E9E9E` 是否可接受？
4. `EntityMaterialReport` 是否需要在 `materials` CLI 首版就输出，还是留给 `entity-integration`？本 spec 提议后者。

# Spec: item-models

**状态:** 已批准  
**模块:** `item-models`  
**能力图:** `tasks/entity-rendering-capability-map.md`  
**依赖:** `material`, `mesh`, `scene`, `nbt`  
**阻塞:** `entity-mesh`, `block-entity-details`

## Objective

把 `.litematic` 中任意物品栈解析为精确的静态物品网格，供实体手持/装备、
物品展示框、`item_display` 和方块实体物品共用：

- 解析旧版 `tag` 和 1.20.5+ `components` 物品栈。
- 解析 1.20–1.21.3 `models/item` + `overrides`。
- 解析 1.21.4+ `items` 模型树和 `minecraft:item_model` 组件。
- 生成 `builtin/generated` 物品板、方块物品 cuboid 和显示变换。
- 解析物品 tint、display context 和 special 模型描述符。
- 缺失模型/贴图时确定回退并诊断。
- 提供无 IO、无锁、`Send + Sync` 的 `ItemSnapshot`。

本模块不实现 special 模型的实际几何；后续模块注册 handler。

## Scope

### In scope

- 新 crate `blockscope-item`。
- 旧/新物品栈和旧版组件归一化。
- 旧版 `parent`/`textures`/`elements`/`display`/`gui_light`/`overrides`/
  `builtin`。
- 新版 `model`/`composite`/`select`/`range_dispatch`/`condition`/`special`/
  `empty`/`bundle/selected_item`。
- 节点 `transformation`、`tints` 和版本差异。
- 生成物品前后表面、alpha 侧边、HD 缩放、多 layer。
- 方块物品 cuboid、face UV、元素旋转、tintindex。
- display context、左右手、`on_shelf`。
- 现代/旧版 tint 规则。
- special 描述符、handler 注册表和覆盖率报告。
- `cargo xtask item-coverage`。
- 合成资源和本地 client jar 测试。

### Out of scope

- special 几何：箱子、潜影盒、旗帜、床、头颅、盾牌、三叉戟、潮涌核心、
  装饰罐、铜傀儡雕像、收纳袋选中物品等。
- 实体/方块实体世界变换、附着和动画。
- 附魔光效、耐久条、物品数量堆叠、GUI/提示框、GUI 动画字段。
- 非 `minecraft:` namespace 的 item model / 模型 / 贴图。
- 世界时间、维度、队伍、地图颜色和生物群系的真实求值；使用确定性默认值。
- modded 物品注册表；未知 id 使用物品占位网格。

## Version Boundaries

| Data version | Item definition |
| ------------ | --------------- |
| `< 4189` | `assets/minecraft/models/item/<id>.json` + `overrides` |
| `>= 4189` | `assets/minecraft/items/<path>.json` 模型树 |

`4189` 对应 1.21.4。新版优先使用 `minecraft:item_model` 组件，否则使用 item id。
首版只解析 `minecraft:` namespace；其他 namespace 回退并计入
`unsupported_namespaces`。

## Data Model

```rust
pub struct ItemRenderer {
    source: AssetSource,
    models: HashMap<ItemModelKey, Arc<ItemModel>>,
    textures: RefCell<TextureSet>,
    diagnostics: ItemDiagnostics,
    handlers: SpecialItemHandlers,
}

impl ItemRenderer {
    pub fn open(source: AssetSource) -> Result<Self, ItemError>;
    pub fn prepare(&mut self, stack: &ItemStack, data_version: i32);
    pub fn snapshot(&self) -> ItemSnapshot;
    pub fn register_special_handler(&mut self, kind: impl Into<String>);
}

pub struct ItemSnapshot { /* immutable */ }

impl ItemSnapshot {
    pub fn resolve(
        &self,
        stack: &ItemStack,
        data_version: i32,
        context: &ItemRenderContext,
    ) -> ItemMesh;
    pub fn textures(&self) -> &TextureSet;
    pub fn diagnostics(&self) -> &ItemDiagnostics;
}

pub struct ItemMesh {
    pub quads: Vec<ModelQuad>,
    pub special: Option<SpecialItemModel>,
    pub gui_light: GuiLight,
    pub kind: ItemMeshKind,
    pub bounds: [f32; 6],
    pub diagnostics: ItemDiagnostics,
}
```

- `ItemSnapshot` 必须 `Send + Sync`，`resolve` 不进行 IO、不加锁。
- `quads` 使用方块单位，已应用 display 和节点变换；`special` 非空时由 handler
  生成几何。
- 物品 quad 清空 `cullface` 且 `shade = false`。

## Item Stack

```rust
pub struct ItemStack {
    pub id: String,
    pub count: u32,
    pub components: NbtCompound,
    pub legacy_tag: Option<NbtCompound>,
}
```

- 旧版 `id`/`Count`/`tag`，新版 `id`/`count`/`components`。
- 旧 tag 保留，并归一化访问器：damage、custom model data、dyed color、
  potion contents、firework explosion、trim、block state、
  charged projectiles、profile、map id。
- `item_model` 返回 `minecraft:item_model` 组件。
- 无 id 返回 `None`；非法 count 回退 1 并诊断。

## Render Context

```rust
pub struct ItemRenderContext {
    pub display_context: ItemDisplayContext,
    pub using_item: bool,
    pub use_ticks: u32,
    pub pull: f32,
    pub charged: bool,
    pub charged_firework: bool,
    pub broken: bool,
    pub time: f32,
    pub dimension: Dimension,
    pub local_time: Option<String>,
    pub compass_angle: f32,
    pub bundle_selected: bool,
    pub holder_type: Option<String>,
}
```

默认值包含 `Fixed`、time 0、Overworld、无 local time、compass 0、
bundle 未选中。禁止读取系统时钟或随机数。

## Legacy Models

- `parent` 继承 textures/elements/display/gui_light。
- `builtin/generated` 生成物品板；`builtin/entity` 返回 special 描述符。
- `overrides` 选择最后一个所有 predicate 都满足的模型。
- predicate：damage、damaged、broken、custom_model_data、pulling、pull、
  blocking、charged、firework、cast、angle、time、throwing、trim_type。
- 未知 predicate 不匹配并诊断。

## Modern Definitions

`transformation` 从 26.1 可用。支持：

- `model`：model path + tints
- `composite`：子模型列表 + transformation
- `select`：property + cases + fallback
- `range_dispatch`：property + scale + entries + fallback；`use_cycle` 读取 period
- `condition`：property + on_true/on_false
- `special`：base + model type/options + transformation
- `empty`
- `bundle/selected_item`

Property 覆盖 display_context、using_item、broken、charge_type、
crossbow/pull、fishing_rod/cast、use_cycle、use_duration、trim_material、
block_state、has_component、compass、time、context_dimension、local_time、
bundle/has_selected_item、custom_model_data、holder_type、keybind_down、
extended_view、view_entity。未知 property 使用 fallback 并诊断。

## Geometry

### Generated

- `layer0..layer4`，前后表面 z=7.5..8.5。
- alpha 边界生成 1/16 厚侧边；连续 run 合并。
- HD 贴图按像素缩放。
- 缺贴图使用灰色占位；全透明层跳过。
- 渲染层：全不透明 Opaque，有 alpha 0 Cutout，有半透明 Translucent。
- layer 间加极小 z 偏移避免同深度遮挡。

### Cuboid

- 复用 material parent/element 解析。
- 元素旋转、face UV/rotation、tintindex。
- 不应用 blockstate 旋转/uvlock；清空 cullface；`shade = false`。
- 无几何时返回 Empty/Missing 并诊断。

### Transforms

- display transform 先应用，再应用 26.1+ 节点 transformation。
- composite/select/range/condition 的 transformation 与子变换组合。
- 左右手镜像 translation.x 和 rotation.y/z。
- `on_shelf` 使用 `on_shelf`，缺失回退 `fixed`。
- 输出归一化到方块单位。

## Tints

- constant、dye、grass、potion、map_color、firework、team、
  custom_model_data。
- 旧版按 item id 规则：皮革/狼甲、药水/tipped arrow、firework star、
  filled map、草/树叶。
- potion 自定义颜色优先，其次内置 potion 表，最后 default。
- firework 单色直接使用，多色取 RGB 平均，无颜色用 default。
- 草色使用固定 plains 颜色；未知 tint 使用白色并诊断。

## Special Models

```rust
pub struct SpecialItemModel {
    pub kind: String,
    pub base: Option<String>,
    pub options: BTreeMap<String, serde_json::Value>,
    pub display: ItemTransforms,
    pub gui_light: GuiLight,
    pub transformation: Transform,
}
```

已知 kind：banner、bed、bell、book、bundle/selected_item、chest、conduit、
copper_golem_statue、decorated_pot、end_cube、hanging_sign、head、player_head、
shield、shulker_box、standing_sign、trident。

版本窗口：

- `bed`、`standing_sign`、`hanging_sign`：1.21.4–26.1。
- `bell`、`book`、`end_cube`：26.1+。
- `copper_golem_statue`：1.21.9+。
- `player_head`：1.21.6+。

未注册 handler 保留描述符、不生成 quad，并计入 `missing_special_handlers`。

## Coverage

```text
cargo xtask item-coverage --jar <client.jar> --version 26.2
cargo xtask item-coverage --jar <client.jar> --version 26.2 --require-complete
```

- 现代扫描 `assets/minecraft/items/*.json`。
- 旧版扫描 `models/item` 根模型，排除被 parent/override 引用的子模型。
- 每个条目用默认物品栈和 Fixed 上下文解析。
- 报告 generated/cuboid/composite/special/empty/missing、unsupported
  definition/namespace/property/tint、缺失贴图和缺失 handler。
- `--require-complete` 在任一缺口时失败。

## Missing Data

- 未知 item：洋红 16x16x1 占位板。
- 已知 item 缺模型/贴图：中性灰占位板。
- 缺 layer0 且无 elements：空网格 + 诊断。
- 缺 display context：identity。
- 缺 tint：白色。
- 所有回退确定，不 panic，不静默丢弃整件物品。

## Snapshot

- `prepare` 加载定义、所有分支、special base 和贴图。
- `snapshot` 克隆模型缓存、`TextureSet` 和诊断。
- `resolve` 只做模型选择、tint 和变换。
- 并发 resolve 必须确定。

## Commands

```powershell
cargo build --workspace
cargo test -p blockscope-item
cargo test -p blockscope-material
cargo xtask check
cargo xtask item-coverage --jar <client.jar> --version 26.2
```

## Project Structure

```text
crates/item/src/lib.rs
crates/item/src/stack.rs
crates/item/src/definition.rs
crates/item/src/modern.rs
crates/item/src/property.rs
crates/item/src/model.rs
crates/item/src/transform.rs
crates/item/src/tint.rs
crates/item/src/special.rs
crates/item/src/snapshot.rs
crates/item/src/coverage.rs
crates/material/src/display.rs
crates/material/src/model.rs
crates/material/src/source.rs
xtask/src/tasks.rs
```

## Testing Strategy

- 旧/新物品栈、组件归一化、缺字段和非法 count。
- 旧版 generated/handheld/builtin/overrides/display。
- 新版 model/composite/select/range/condition/special/empty、item_model。
- generated 前后表面、alpha 侧边、多 layer、HD、缺贴图、透明层。
- cuboid、元素旋转、face UV、tintindex、无 cullface。
- tint：constant/dye/grass/potion/firework/map/custom model data 和旧版规则。
- display context、左右手、on_shelf。
- special 描述符、版本窗口、handler 注册表。
- snapshot `Send + Sync`、无 IO、并发确定性、纹理 ID 稳定。
- 合成覆盖率包、本地 client jar 扫描。
- 全量 `cargo xtask check`。

## Boundaries

- **Always:** 缺失数据有诊断；snapshot 不可变；不提交 Minecraft 资产；
  更新 `tasks/todo.md`。
- **Ask first:** 新增 crate；修改 material API；添加依赖；调整覆盖率门禁；
  实现 special 几何。
- **Never:** 在 item crate 做世界变换；mesh 阶段加载贴图；读取系统时钟；
  随机选择模型；复制 Mojang 代码或资产。

## Success Criteria

- [x] 解析旧版和新版物品栈。
- [x] 支持 `minecraft:item_model` 和 item id 回退。
- [x] 旧版 overrides 和新版模型树选择。
- [x] generated/cuboid/composite/special/empty/missing 结果。
- [x] 现代和旧版 tint 规则。
- [x] display context 和 composite transformation。
- [x] 缺失模型/贴图/属性/tint/handler 有诊断和回退。
- [x] `ItemSnapshot` 无 IO、无锁、`Send + Sync`。
- [x] `cargo xtask item-coverage` 扫描 client jar。
- [x] 合成测试、本地 jar 测试通过。
- [x] `cargo xtask check` 通过。
- [x] 人工评审 spec 后进入实现。

## Known Gaps

- special 几何 handler 尚未注册；26.2 扫描中 62 个 special item 缺几何。
- 本地 26.2 Fabric jar 缺少 64 个 trim 变体贴图；当前回退灰色。
- 草色使用固定 plains 颜色，尚未接入 biome colormap。
- special handler 和 trim 贴图完成前，`item-coverage --require-complete` 保持红色。

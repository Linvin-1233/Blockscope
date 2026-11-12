# Spec: entity-data

**状态:** 已实现  
**模块:** `entity-data`  
**能力图:** `tasks/entity-rendering-capability-map.md`  
**依赖:** 无  
**阻塞:** `entity-catalog`, `entity-materials`, `entity-mesh`

## Objective

把 `.litematic` 的 `Entities` 列表从“只计数、不保留”升级为 Scene IR 中的一等数据：

- 解析 v1 包装格式和 v2+ 直接格式。
- 提取实体 id、位置、朝向、速度和原始 NBT。
- 位置归一化到现有 `Region.origin`（最小角点）坐标系。
- 保持确定性 hash、manifest、统计、内存估算和诊断契约。
- 本模块不渲染实体，只提供后续模型、材质和网格模块所需的稳定输入。

成功标准：含实体的合成 litematic 能通过 `inspect` / `validate` / `stats` 看到正确计数，IR 中的 id、位置、朝向、速度、NBT 与输入一致；无实体文件的输出和 hash 不变。

## Scope

### In scope

- `Entities` 的 v1 和 v2+ 解析。
- `Entity` IR、`Region.entities`、`Scene` 统计和内存估算。
- 位置、朝向、速度、id 的类型检查和归一化。
- 新增/调整诊断码。
- Scene hash 覆盖实体数据。
- 合成 NBT fixture 和单元测试。
- 文档更新：`docs/litematic-format.md`。

### Out of scope

- 实体模型、贴图、mesh、bounds、渲染、动画。
- 实体变体语义（颜色、职业、品种等）的解析；原始 NBT 保留，由 `entity-catalog` 解释。
- manifest 中新增实体明细列表；本模块只保证计数正确。
- 实体 NBT 的独立跳过开关；内存优化留到 `entity-integration` 或后续 slice。
- 方块实体逻辑变更。

## Definitions

### Entity list formats

- **v1:** 每个元素是包装 compound：
  - `Pos`: `List<Double>[3]`，相对 region `Position` 角点；
  - `EntityData`: 完整实体 NBT compound；
  - 可能还有包装层 `id`，作为 `EntityData.id` 的回退。
- **v2+:** 每个元素直接是实体 NBT compound，包含 `id`、`Pos`、`Rotation`，可选 `Motion` 和其他字段。

### Coordinate normalization

Litematica 的实体 `Pos` 相对 region 的 `Position` 角点；现有 `Region.origin` 是该轴的最小角点，`size` 是绝对值。逐轴换算：

```text
local = raw_pos                              if raw_size > 0
local = raw_pos + (abs(raw_size) - 1)        if raw_size < 0
```

示例：`Position.x = 10`、`Size.x = -5`，则 `origin.x = 6`、`size.x = 5`；实体 `Pos.x = -1.5` 对应 `local.x = 3.5`。

`Rotation` 是 `[yaw, pitch]`，单位度，保存为 `[f32; 2]`。`Motion` 是可选 `[f64; 3]`。位置必须是有限值，且每轴 `abs(local) <= max_coordinate as f64`。

实体允许位于方块 region 之外（例如画、物品展示框、悬挂实体）。本模块不按方块 bounds 裁剪；渲染 bounds 和距离策略由 `entity-mesh` 负责。

## Data Model

```rust
// crates/scene/src/entity.rs
#[derive(Debug, Clone, PartialEq)]
pub struct Entity {
    pub id: String,
    pub local_pos: [f64; 3],
    pub rotation: [f32; 2],
    pub motion: Option<[f64; 3]>,
    pub data: NbtCompound,
}
```

- `id` 是规范化的资源位置：空字符串或含空白字符视为无效；无命名空间的 id 补 `minecraft:` 前缀；大小写保留，由 catalog 负责匹配。
- `local_pos` 是归一化后的 region-local 坐标，单位方块。
- `rotation` 缺失或无效时默认为 `[0.0, 0.0]`。
- `motion` 缺失或无效时为 `None`。
- `data` 保留实体 payload 原始 NBT；v1 使用 `EntityData`，v2+ 使用整个 compound。解析不修改 `data`，避免 hash 和变体字段被无意改写。

`Region` 变更：

```rust
pub struct Region {
    // ...
    pub entities: Vec<Entity>,
    // entity_count 移除，统一使用 entities.len()
}
```

移除 `Region.entity_count`，避免计数和列表两个事实来源。`BlockStatistics.entities`、`ManifestRegion.entities`、hash 和内存估算都从 `entities.len()` 计算。

## Parsing Rules

| 字段       | 类型                    | 必需 | 规则                                                                 | 失败处理                                      |
| ---------- | ----------------------- | ---- | -------------------------------------------------------------------- | --------------------------------------------- |
| `id`       | String                  | 是   | 规范化资源位置；v1 回退到包装层 `id`                                 | 使用 `minecraft:unknown`，产出 `MISSING_ENTITY_ID` 警告 |
| `Pos`      | List<Number>[3]         | 是   | 接受整数/浮点数值；v1 优先包装层 `Pos`，回退 `EntityData.Pos`        | 跳过该实体，产出 `INVALID_ENTITY` 警告        |
| `Rotation` | List<Number>[2]         | 否   | 缺失用 `[0, 0]`；存在但类型/长度错误时用默认值并产出 `INVALID_ENTITY` | 保留实体，使用默认朝向                        |
| `Motion`   | List<Number>[3]         | 否   | 缺失为 `None`；存在但类型/长度错误时忽略并产出 `INVALID_ENTITY`      | 保留实体，`motion = None`                     |
| payload    | Compound                | 是   | v1 必须是 `EntityData` compound；v2+ 元素必须是 compound             | 跳过该实体，产出 `INVALID_ENTITY` 警告        |

补充规则：

- 列表元素顺序就是实体顺序；不去重、不排序。同一位置允许多个实体。
- 非有限 `Pos`（NaN/Inf）视为无效并跳过。
- 数值读取使用 checked conversion；溢出或超出 `max_coordinate` 视为无效并跳过。
- 单个实体解析失败不终止整个文件；只有 `Entities` 列表本身类型错误才由容器层返回硬错误。
- `max_entities` 仍在容器层检查，超限返回 `RESOURCE_LIMIT`。

## Diagnostics

| Code                  | Severity | 触发条件                                                       |
| --------------------- | -------- | -------------------------------------------------------------- |
| `MISSING_ENTITY_ID`   | Warning  | 实体缺少字符串 `id`，使用 `minecraft:unknown`                  |
| `INVALID_ENTITY`      | Warning  | 元素不是 compound、`Pos` 缺失/非法/非有限/超限、可选字段非法   |
| `ENTITIES_IGNORED`    | 删除     | 不再使用；实体默认解析，不再产出“counted but not rendered”     |

诊断按实体列表顺序追加，保证确定性。`docs/litematic-format.md` 的第 6 节同步更新，删除“只计数”描述。

## Statistics, Heap, Hash, Manifest

- **Statistics:** `BlockStatistics.entities = sum(region.entities.len())`，溢出返回 `STATISTICS_OVERFLOW`。
- **Heap:** `Scene::heap_bytes` 计入 `Region.entities` 的 `Vec` 容量、每个 `Entity` 的 id 容量和 `data` 的 NBT 堆占用；沿用 `nbt_compound_heap_bytes`。
- **Hash:** 在现有 `blockscope-scene-v1` 域内，用 `entities.len()` 替换 `entity_count`，然后按列表顺序 hash 每个实体的 `id`、`local_pos` 三个 `f64::to_bits`、`rotation` 两个 `f32::to_bits`、`motion` 是否存在及三个 `f64::to_bits`、以及 `data` NBT。无实体文件的 hash 与当前版本逐字节一致。
- **Manifest:** `ManifestRegion.entities` 和 `ManifestStatistics.entities` 继续是计数字段，schema 不变。`inspect` / `stats` 能看到真实解析后的数量。实体明细不在本模块输出。

## Commands

```powershell
cargo build --workspace
cargo test -p blockscope-core
cargo test -p blockscope-scene
cargo test -p blockscope-cli
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
just check
```

Golden manifest 只在有意改变 manifest/hash 时更新：

```powershell
$env:UPDATE_GOLDEN = "1"
cargo test -p blockscope-cli --test golden
Remove-Item Env:UPDATE_GOLDEN
```

## Project Structure

```text
crates/scene/src/entity.rs          Entity IR
crates/scene/src/region.rs          Region.entities
crates/scene/src/scene.rs           heap_bytes
crates/scene/src/statistics.rs      entity count
crates/scene/src/hash.rs            entity hash
crates/scene/src/manifest.rs        count mapping
crates/scene/src/diagnostic.rs      diagnostic codes
crates/litematic/src/data.rs        Entities parsing
crates/litematic/src/scene_builder.rs
crates/litematic/tests/region_data.rs
crates/scene/tests/
crates/cli/tests/golden.rs
crates/cli/tests/support/mod.rs
docs/litematic-format.md
```

## Code Style

沿用 workspace 现有风格：Rust 2024，`rustfmt`，4 空格，snake_case 函数/变量，PascalCase 类型；注释解释意图，不复述代码；文件保持在 800 行以内。

解析辅助函数优先返回 `Option`/`Result`，由调用方决定诊断和跳过，避免在深层函数里直接构造 `Diagnostic`。示例：

```rust
fn read_entity_position(compound: &NbtCompound) -> Option<[f64; 3]> {
    let values = match compound.get("Pos") {
        Some(NbtValue::List(list)) => &list.values,
        _ => return None,
    };
    let [x, y, z] = values.as_slice() else {
        return None;
    };
    Some([read_f64(x)?, read_f64(y)?, read_f64(z)?])
}
```

## Testing Strategy

### Unit tests (`crates/litematic/tests/region_data.rs`)

- v2+ 直接实体：id、Pos、Rotation、Motion、原始 NBT 全部保留。
- v1 包装实体：`EntityData` + 包装层 `Pos` 正确解析；包装层 `id` 回退生效。
- 缺少 `Pos`、`Pos` 长度错误、NaN/Inf、超出 `max_coordinate`：实体被跳过并产出 `INVALID_ENTITY`。
- 缺少 `id`：实体保留为 `minecraft:unknown` 并产出 `MISSING_ENTITY_ID`。
- 缺少 `Rotation`：默认 `[0, 0]`；非法 `Rotation` 产出警告但保留实体。
- 同一位置多个实体全部保留，顺序不变。
- 负尺寸 region 的位置归一化，覆盖正负小数和边界值。
- 实体位于方块 region 外但在坐标限制内时保留。
- `entity_count` 相关旧测试改为 `entities.len()` 断言。

### Scene tests (`crates/scene/tests/`)

- `Scene::heap_bytes` 随实体 NBT 增长。
- `scene_hash` 对实体 id、位置、朝向、Motion、NBT 的任一变化敏感。
- 无实体场景的 hash 与当前实现一致。
- manifest 的 region/statistics 实体计数正确。

### CLI tests

- 新增含实体的 golden fixture，`inspect` / `stats` 报告正确计数。
- 无实体 golden manifest 不因本模块改变。
- `validate` 对含非法实体的合成文件返回成功并带警告，不 panic。

### Gate

`just check` 全量通过；`cargo test --workspace` 在 Windows 和 Linux 通过。

## Boundaries

- **Always:** 保持解析确定性；对不可信 NBT 使用 checked arithmetic；每个被丢弃的实体都有诊断；不提交真实 `.litematic` 或 Minecraft 资产；更新 `tasks/todo.md`。
- **Ask first:** 修改 manifest schema；新增 CLI 参数；提升 scene hash 域版本；改变 `Region` 公共字段语义；引入新依赖。
- **Never:** 在 `entity-data` 中实现模型/贴图/渲染；静默丢弃实体；复制 Mojang 代码或游戏资产；为了让测试通过而删除诊断或放宽限制。

## Success Criteria

- [ ] v1 和 v2+ 合成 fixture 均能解析为预期的 `Entity` 列表。
- [ ] 负尺寸 region 的实体位置与方块坐标系统一致。
- [ ] 所有实体错误路径都有稳定诊断码，且不 panic、不中止整个文件。
- [ ] `BlockStatistics.entities`、manifest 计数和 `Scene::heap_bytes` 正确。
- [ ] 无实体文件的 scene hash 与当前版本一致；含实体文件的 hash 覆盖全部实体字段。
- [ ] `cargo fmt --all --check`、clippy 和 `cargo test --workspace` 通过。
- [ ] 文档和 `tasks/todo.md` 更新完成。
- [ ] 代码评审通过后才进入 `entity-catalog`。

## Open Questions

1. `inspect` / manifest 是否需要在 `entity-data` 就输出实体明细（id、位置、朝向）？本 spec 提议只保证计数，明细留给 `entity-integration`，避免 1M 实体撑爆 JSON。
2. Scene hash 域是否保持 `blockscope-scene-v1` 以兼容无实体文件的 hash？本 spec 提议保持，并在文档中说明实体数据是 v1 的扩展字段。
3. 实体位置超出方块 region 但仍在 `max_coordinate` 内时是否保留？本 spec 提议保留，渲染 bounds 和距离策略由 `entity-mesh` 决定。
4. `EntitiesIgnored` 诊断是否直接删除？本 spec 提议删除；如果以后增加实体跳过开关，再引入新的 `ENTITIES_SKIPPED`。
5. v1 包装层 `Pos` 与 `EntityData.Pos` 冲突时，是否以包装层为准？本 spec 提议包装层优先，因为 Litematica 在读取 v1 时会把包装层位置写回实体 NBT。

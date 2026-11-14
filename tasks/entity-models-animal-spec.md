# Spec: entity-models-animal

**状态:** 已批准（2026-11-13）
**模块:** `entity-models-animal`  
**能力图:** `tasks/entity-rendering-capability-map.md`  
**依赖:** `entity-catalog`, `entity-materials`, `entity-mesh`, `item-models`

## Objective

补齐目标版本并集中的全部动物实体及其离线可见静态变体，而不是只增加注册项。
沿用已批准的 1.20–1.21.11 与 26.1–26.3 版本窗口；本地 26.2 jar 仅是其中一个
验证来源，不代表已验证其他版本。玩家、动画、AI 和网络皮肤查询仍不在范围内。

## Scope and inventory

- 先从目标版本的原版实体注册表确定动物清单，逐项记录版本范围和覆盖状态；
  不能以当前少量内置注册项作为“全部动物”的分母。
- 已有 cow/pig/chicken/sheep/horse 也必须重新验证几何、UV、材质及字段版本差异。
- 后续包括 rabbit/wolf/cat/fox、马科和骆驼类、农场与野生动物、鸟类、鱼类、
  水生和两栖动物、昆虫及其他目标版本新增动物；最终清单以版本注册表为准。
- 覆盖 adult/baby、皮毛/颜色/类型、驯服项圈、剪毛、鞍具及可见装备等持久化字段。
- NBT 保存的 sitting/sleeping 等姿态需要独立测试；没有保存的动画状态使用确定性
  静态默认姿态，不执行 tick、不模拟随机行为。

## Project structure and ownership

- 专属数据：`crates/entity/data/models/animal/**` 和按动物组拆分的实体 JSON。
- 专属测试：动物模型解析测试、动物材质测试、合成资源包和 NBT fixture。
- 集成负责人独占 `catalog.rs` 的 includes、共享 DSL/mesh、审计映射、公共真实 jar
  测试、覆盖报告、changelog 和 `tasks/todo.md`；子 agent 不同时修改这些文件。
- 文档位于 `docs/entity-catalog.md` 与 `docs/entity-mesh.md`，由集成负责人汇总。

## Commands

```powershell
cargo test -p blockscope-entity -p blockscope-material -p blockscope-entity-mesh
cargo xtask entity-model-audit --jar fixtures/private/texture/26.2-Fabric.jar --libraries "$env:LOCALAPPDATA\Temp\blockscope-mc-libs"
$env:MINECRAFT_CLIENT_JAR = (Resolve-Path fixtures/private/texture/26.2-Fabric.jar).Path
cargo test -p blockscope-entity-mesh --test real_jar -- --ignored
cargo fmt --all --check
cargo xtask check
```

## Code style

Rust 使用 rustfmt，标识符 snake_case/PascalCase；JSON 沿用 camelCase schema，
文件不超过 800 行。例如 `"family": "cow_baby"`，审核前保持 `"reviewed": false`。

## Testing strategy and success criteria

1. 每个目标版本的动物 ID、变体、贴图选择和保存字段均有显式状态；未知来源标记未验证。
2. 先写失败测试再实现；覆盖变体优先级、缺失/非法 NBT、材质缓存隔离与旧新字段。
3. 审计比较完整 part/slot 集合；不支持的 part scale 或 UV scale 必须报错而非静默忽略。
4. 独立检查最终顶点和六面 UV，包含层级旋转、膨胀、缩放、零厚度部件与外层材质。
5. 合成资产保证 CI 可重现；真实 jar 测试验证所有选择分支，而非只验证默认贴图存在。
6. 逐模型、逐变体记录 reviewed；AI 对照原版几何自检、固定相机视觉交叉核查并
   抽样人工验收后才能设为 true，由覆盖工具强制检查；JSON 审计不能替代视觉验收。
7. 覆盖未满、版本未验、视觉未验均不能宣称模块完成或满足发布门禁。

## Boundaries

- Always：保留现有脏工作树；按目录分工；报告实际测试结果与未覆盖项。
- Ask first：修改公共 DSL、增加依赖、改变版本窗口或发布验收标准。
- Never：提交游戏资产、jar、私有 litematic 或反编译源码；复制无许可证参考仓库代码；
  用近似模型、跳过测试或改低门禁掩盖缺口。

## Open questions

- 本地缺少的历史/新版本 jar 和视觉参考如何提供？没有来源时保持未验证状态。

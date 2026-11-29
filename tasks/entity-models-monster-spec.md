# Spec: entity-models-monster

**状态:** 已批准（2026-11-13）
**模块:** `entity-models-monster`  
**能力图:** `tasks/entity-rendering-capability-map.md`  
**依赖:** `entity-catalog`, `entity-materials`, `entity-mesh`, `item-models`

## Objective

补齐 1.20–1.21.11 与 26.1–26.3 并集中的非人形怪物精确模型、可见静态状态和
材质。僵尸、骷髅、村民、灾厄村民和猪灵等已列入 humanoid 清单的实体仍归
`entity-models-humanoid`；enderman 等按能力图归 monster。归属以统一清单为准，
不按外观重新分类，避免重复拥有同一实体。

## Scope and inventory

- 由各版本原版实体注册表确定完整清单，记录 ID、版本、模型、变体、handler、
  测试和审核状态；已注册不等于可渲染，更不等于已验收。
- 重新验证现有 creeper/spider/cave_spider/enderman 的几何、外层与缩放。
- 后续包括 slime/magma_cube、blaze/ghast、phantom、guardian/elder_guardian、
  shulker、silverfish/endermite、ravager、warden、wither、ender_dragon 及其他
  目标版本怪物；最终实体归属和清单由集成负责人统一维护。
- 覆盖持久化大小、颜色、附着面、持有方块、盔甲/物品附件与静态默认姿态。
- 透明外壳和眼睛纹理应有正确几何及材质；独立的发光照明、动画、粒子和攻击
  特效不因“眼睛贴图存在”而被宣称已实现。

## Project structure and ownership

- 专属数据：`crates/entity/data/models/monster/**` 与按怪物组拆分的实体 JSON。
- 专属测试：怪物模型、材质、变体和最终顶点的测试及合成 fixture。
- 集成负责人独占 includes、共享 mesh/DSL、审计映射、覆盖工具、公共真实 jar
  测试、changelog 和 `tasks/todo.md`。新增特殊处理需要先交付接口需求。
- 文档沿用 `docs/entity-catalog.md` 与 `docs/entity-mesh.md`，统一汇总。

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

沿用 rustfmt 与现有 JSON schema，每文件不超过 800 行。实体 ID 如
`minecraft:slime`，family ID 如 `slime`；新增引用必须与 family 注册同时集成。

## Testing strategy and success criteria

1. builtin catalog 必须完整构造成功，禁止悬空 family 和 handler 引用。
2. 先写失败测试，覆盖 Size 等大小边界、颜色、方向和非法/缺失字段。
3. 审计同时检查缺少和多余几何；遇到尚不支持的 scale/UV 语义直接报告阻塞。
4. 对运行时缩放、层级、零厚度面、外壳透明与 UV 另做最终网格断言，避免生成器
   与审计器共享同一错误而一起通过。
5. 每种已声明模型/材质分支有合成集成测试；真实 jar 检查纹理与精确层，记录版本。
6. 逐模型、逐变体记录 reviewed；AI 对照原版几何自检并抽样人工验收后才能设为
   true，由覆盖工具强制检查。完整并集和特殊实体门禁未满足不得报全量完成。

## Boundaries

- Always：隔离文件归属；保留其他改动；测试失败报告根因，不只汇报通过数量。
- Ask first：共享变换/UV 实现、公共类型、依赖或验收标准的变化。
- Never：提交 Minecraft 资产或私有样本；复制无许可证仓库代码；以临时近似体或
  手动将 reviewed 改为 true 替代验收。

## Open questions

- Boss 与复杂特殊状态的原版视觉参考尚需本地验证来源；缺少版本不做等价性假设。

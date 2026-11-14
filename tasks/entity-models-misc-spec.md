# Spec: entity-models-misc

**状态:** 已批准（2026-11-13）
**模块:** `entity-models-misc`  
**能力图:** `tasks/entity-rendering-capability-map.md`  
**依赖:** `entity-catalog`, `entity-materials`, `entity-mesh`, `item-models`, `text-rendering`

## Objective

补齐 1.20–1.21.11 与 26.1–26.3 并集里不属于 humanoid/animal/monster 的实体，
尤其是掉落物、载具、投射物、展示实体和特殊 handler，避免普通模型覆盖率掩盖缺失。

## Scope and inventory

- 依据版本注册表列出所有剩余 ID，包括船/筏及箱子变体、矿车、投射物、经验球、
  掉落物、画、展示框、盔甲架、拴绳结、末地水晶、显示实体及无普通可见网格的实体。
- 无可见几何的实体要有显式原版依据和测试，不能用未知占位盒算完成。
- 掉落物 `minecraft:item` 与 item_display/item_frame 分别验收：读取 Item stack，
  掉落物使用 ground context，展示框使用 fixed，item_display 按保存的展示上下文
  处理；分别覆盖方块物品、生成物品、stack 数量和确定性静态摆放。
- 物品栈兼容旧 `Count`/`tag` 和新 `count`/`components` 的版本化字段；特殊物品
  handler 缺失要诊断，不能因通用物品模型模块存在就宣称全部掉落物精确。
- 静态快照不播放 bob/spin 动画；默认相位必须明确且可复现，不读取系统时间。
- 展示实体矩阵、展示框方向、画变体、盔甲架姿态和装备分别测试，不能相互代替。
- 方块实体仍归独立 `block-entity-models`/`block-entity-details`，不扩大本模块边界。

## Project structure and ownership

- 数据按 `crates/entity/data/models/misc/**` 与对应实体组拆分；保留现有 misc 数据。
- 掉落物、载具、展示、投射物可分配不同 agent；共享 special registry、item API、
  mesh 路由、catalog includes 和审计映射只由集成负责人修改。
- 测试位于 `crates/entity/tests`、`crates/entity-mesh/tests` 和 `crates/item/tests`，
  使用独立测试文件避免共享冲突；文档沿用 `docs/entity-mesh.md` 与 `docs/item-models.md`。

## Commands

```powershell
cargo test -p blockscope-item -p blockscope-entity -p blockscope-material -p blockscope-entity-mesh
$env:MINECRAFT_CLIENT_JAR = (Resolve-Path fixtures/private/texture/26.2-Fabric.jar).Path
cargo test -p blockscope-entity-mesh --test real_jar -- --ignored
cargo xtask entity-coverage
cargo fmt --all --check
cargo xtask check
```

## Code style

使用现有 Rust/JSON 约定，每文件不超过 800 行。例如实体 `minecraft:item` 引用
物品子系统，不在实体 JSON 中复制完整物品几何；审核前保持 reviewed=false。

## Testing strategy and success criteria

1. 完整版本清单的每个 ID 有可渲染结果或有依据的不可见处理，无缺失 handler。
2. 先写失败测试；Item 缺失/空栈、大小写字段、数量阈值和组件解析分别验证。
3. 合成纹理验证掉落物 ground transform、展示框 fixed 与 item_display 上下文、
   物品高度/缩放、平面与方块模型、堆叠副本、
   世界位置、朝向、bounds、重复渲染确定性及明确的降级诊断。
4. 特殊物品需要 handler 级测试，不能用普通石头/钻石通过推断所有物品可用。
5. 覆盖 NBT 到 CLI 输出的端到端渲染、网格导出、相机边界和禁用实体开关。
6. 逐模型、逐变体记录 reviewed；AI 对照原版几何自检、固定视觉样本核查并抽样
   人工验收后才能设为 true，由覆盖工具强制检查；并集覆盖未满不得发布。

## Boundaries

- Always：尊重现有脏工作树；集中修改公共接口；报告已验证版本和降级情况。
- Ask first：新增依赖、修改公共协议、共享 item/mesh 契约或验收标准。
- Never：提交游戏资产/私有 litematic、复制无许可证代码、网络查询皮肤、执行 tick，
  或用占位盒替代必须实现的特殊实体 handler 来通过发布门禁。

## Open questions

- 缺少参考 jar 的版本、载具差异和特殊物品视觉验收仍需本地参考；保持未验证。

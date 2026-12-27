# Spec: block-entity-models

**状态:** 已批准（2026-12-26）  
**模块:** `block-entity-models`  
**能力图:** [实体渲染](entity-rendering-capability-map.md)  
**依赖:** `entity-mesh`、现有 `scene` / `mesh` / `material`

## Objective

让目标版本中的方块实体得到正确的静态几何，而不是把注册项、方块状态模型或
占位盒当作完整支持。范围为已批准的 1.20–1.21.11 与 26.1–26.3 并集。
本规格只负责模型、状态、材质槽和绘制所有权；文字、图案、皮肤和展示物品由
[block-entity-details](block-entity-details-spec.md) 提供。

用户已确认本次完成范围包含方块实体；这不等于已批准本规格中的接口决策。

## Existing behavior and evidence

- `BlockEntity` 已保存 region-local 坐标、id 和 NBT，不能再解析一份平行 Scene IR。
- 普通立式/墙上告示牌已有几何和正反面文字，应迁移或复用，不重写一套。
- `crates/material/src/chest.rs` 已按方块状态生成闭合箱体、箱盖、锁扣和单双箱
  贴图；因此“所有箱子都没有几何”不是当前代码事实。
- [26.2 清单](block-entity-inventory.md) 是发现入口，不是版本并集或完成证明。
  其中 `Open`、`Peek`、shake 等名称尚不能作为持久化字段契约：必须区分实际保存
  的 NBT 和客户端运行时状态。

## Scope and inventory

实现前从每个受支持版本的注册表建立显式清单。每条记录包含：方块实体 id、
关联方块状态、版本区间、基础模型来源、附加 renderer、已消费 NBT 路径、
静态默认状态、几何证据、测试和 reviewed 状态。分母不能只取私有样本中出现的类型。
没有专用 renderer 的类型也必须明确记录“由普通方块模型完整负责”的依据。

| 类型组 | 必须覆盖的静态结果 |
| --- | --- |
| 箱子 | 普通、陷阱、末影、铜及氧化/涂蜡种类，单双箱、朝向、接缝、锁扣 |
| 潜影盒 | 无色及 16 色、六向放置、壳体/盖体；无持久化开合值时闭合 |
| 告示牌 | 立式、墙式、悬挂、墙式悬挂，各木种、rotation/facing/attached |
| 旗帜 | 立式/墙式、杆、横梁和确定性静止布面；颜色/图案交给 details |
| 头颅 | 骷髅、凋灵骷髅、僵尸、苦力怕、龙、猪灵、玩家等版本注册种类及墙式 |
| 床 | 所有颜色、head/foot、朝向，边界处只画保存的半床，不虚构邻块 |
| 饰纹陶罐 | 罐体、颈部、口沿、四面独立材质槽，朝向与破裂状态 |
| 讲台/附魔台 | 复用已有方块主体；书本独立层，不重复生成台座 |
| 潮涌核心/钟 | 模型和静态方向；不虚构激活、摇摆或客户端 tick 状态 |
| 信标/末地传送门/折跃门 | 基座与确定性静态可见层；光束依赖的上下文显式记录 |
| 刷怪笼/试炼刷怪笼/宝库 | 复用方块主体；内部展示内容挂点由 details 填充 |
| 营火/可疑方块/置物架 | 复用主体，提供已核对的物品挂点 |
| 移动活塞 | 读取实际保存的移动状态、方向、进度及承载方块，不模拟下一 tick |
| 铜傀儡雕像等新增类型 | 版本清单中的专用模型、氧化/姿态选择和朝向 |
| 其他注册类型 | 普通模型负责、专用模型负责或无可见层必须逐项有依据 |

## State semantics

1. 方块状态决定放置方向和种类，NBT 只决定该类型实际保存的可见状态。
2. 没有保存在 litematic 中的动画输入使用有来源的确定性静止姿态，不把猜测的
   `Open`、墙钟时间或随机数当作证据。不为闭合箱子制造“开盖缺失”诊断。
3. 持久化字段的旧新名称、范围和优先级按版本记录。非法类型/值产生稳定诊断；
   可恢复时使用该类型的默认静态状态，不影响其他方块。
4. 只读取 Scene 内的邻接上下文；不得把区域外未知世界推断为空气或实体方块。
   双箱跨 region 的匹配基于世界坐标、方块种类、朝向和左右半；重叠区域沿用现有
   Scene 规则，不新增另一种世界合并语义。
5. 无 NBT 记录但有床、箱子等方块状态时仍有基础几何。NBT 被显式忽略时基础
   几何不消失，细节缺失由集成层报告。
6. 光束或效果若依赖未保存的世界/运行时状态，记录上下文不足，不生成任意长度
   或以替代盒冒充精确结果。静态 phase 与客户端对照证据是完成该类型的条件。

## Provider contracts

沿用现有 crate 边界，不新增 workspace crate 或依赖。

- **输入:** Scene 的只读 region/坐标/方块状态、可选 `BlockEntity` NBT、data version；
  资源准备阶段另外持有现有 `AssetSource`。
- **准备输出:** 不可变、可共享的模型/材质快照，以及每个需替换基础模型的位置的
  绘制所有权。几何与细节使用同一解析结果，不能分别猜测字段或朝向。
- **模型输出:** 现有模型/quad 图元、材质槽、挂点、实际几何 bounds、已消费路径、
  诊断。模型空间 Y-up、每方块 16 单位，最终沿用 page-local 存储。
- **所有权:** 每一层只有一个生产者。完全由 typed 模型替换的旧模型不再提交；
  details-only 类型保留主体。遮挡/cull 规则单独表达，禁止把“跳过旧几何”伪装成
  空气导致邻面遗漏。现有箱子/告示牌的正确几何与 UV 不得重复绘制。
- **无 IO 网格阶段:** 贴图、模型及字体只在 prepare 时读取；网格构建只消费快照。
- **组合:** 复用纹理 ID 合并、PageBuilder、坐标检查和 mesh 限制；不克隆整份 NBT、
  不为每个空气方块建立对象、不分配第二个整场景稠密数组。
- **失败:** 未知类型保留可用普通方块模型并诊断；已知但未实现的专用层明确报缺口，
  不能算覆盖完成。几何/纹理/坐标预算耗尽使用现有错误通道，不返回假成功。

具体 Rust 签名在本规格批准后的计划中确定；不得引入 `mesh -> entity-mesh` 反向依赖。
若模型 mask/override 需要 mesher 接口，由 `mesh` 定义窄契约、上层实现。

## Diagnostics and coverage

新增稳定 code 的最终名称沿用现有 `ENTITY_MESH_*` 命名方式。至少区分未知类型、
不匹配的 NBT/方块、非法保存状态、缺模型、缺贴图、缺上下文和资源限制。
包含 region、方块实体 id、本地位置和索引；不把私有 NBT 全文写入日志。
诊断按 region、位置/记录顺序和 code 固定排序。

覆盖报告区分 registered / geometry implemented / version verified / visually reviewed。
普通模型已完整负责和原版无可见层的记录也须有证据，不可通过空 handler 算完成。
所有模型 reviewed 初始为 false，自动导入和 CI 不修改它。

## Tech stack and project structure

Rust workspace（edition 2024），现有 serde、NBT、图元、纹理、文本和物品模块。

- `crates/entity/`：版本化类型/状态契约，复用现有 registry 约定。
- `crates/material/`：方块状态静态几何和资源准备，复用现有 chest 模型。
- `crates/entity-mesh/`：专用方块实体层、坐标、挂点、细节组合和 bounds。
- `crates/mesh/`：仅必要的通用几何所有权/遮挡契约，不含 NBT 类型分支。
- `xtask/`：版本清单、审计和 gallery 扩展，不创建第二套工具。
- 相应 crate 的 `tests/`：按类型族分文件；私有资源仅放 ignored 目录。

## Code style

Rustfmt、4 空格，snake_case 函数和 PascalCase 类型；JSON 沿用 camelCase、
显式 schemaVersion。文件不超过 800 行，按类型族拆分。

```rust
let world = block_entity.world_pos(region.origin);
// 模型只在准备阶段加载；这里复用只读快照。
```

不在模型数据中复制反编译源码、贴图或完整客户端实现。

## Testing strategy

- 合成 NBT/资源包覆盖每个类型、几何变体、方向和旧新字段；无本地 jar 也能运行。
- 独立检查最终顶点、六面 UV、winding、层级、盖体铰链、镜像和纹理 ID，不能只比较
  与生成器共享实现的 JSON，也不能只断言 quad 数量增加。
- 验证负世界坐标、page/region 边界、双箱缺半/错误邻接、没有 NBT、忽略 NBT、
  非法字段、缺资源及限制边界；旧主体不会与新几何重叠。
- 普通箱子/告示牌已有回归必须保留；所有权修改同时测试相邻方块遮挡和 CPU/DDA
  supplemental 几何一致性，不把非全立方体当 full cube。
- 本地版本 jar 逐分支核对几何/材质；固定相机的孤立样本与原版客户端参考抽样比较。
  26.2 的成功不代表其他版本已验证；视觉评审不由本地重复渲染替代。
- 使用消费者可见结果证明缺失分支会失败，不能通过删除断言、跳过测试或扩大容差过关。

## Commands

现有可执行命令；新增审计参数须在实现后同步帮助和测试，不在此冒充已有命令。

```text
cargo test -p blockscope-entity
cargo test -p blockscope-material
cargo test -p blockscope-entity-mesh
cargo test -p blockscope-mesh
cargo fmt --all --check
cargo clippy -p blockscope-entity -p blockscope-material -p blockscope-entity-mesh -p blockscope-mesh --all-targets -- -D warnings
cargo xtask entity-coverage
cargo xtask check
```

实现时优先运行改动类型及调用端的窄测试，集成发布门禁再执行全量命令。

## Boundaries

- Always：保留用户改动；复用当前管线；记录版本证据；缺口保持可见；更新 todo。
- Ask first：新增依赖/crate、公共协议破坏性变化、版本范围或验收标准变化。
- Never：提交 Minecraft 资产/私有样本、复制无许可证仓库代码、执行 tick、查询网络
  皮肤、用占位/近似几何算精确覆盖、自动设置 reviewed 或降低覆盖门禁。

## Success criteria

- [ ] 版本并集中的每个方块实体类型和相关方块状态有显式归属与来源。
- [ ] 所有专用静态几何、方向和持久化可见状态完成，无重复主体和错误遮挡。
- [ ] 无 NBT/忽略 NBT 时保留正确基础几何，非法/缺失资源路径有稳定诊断。
- [ ] 资源、网格、坐标和嵌套内容限制覆盖准备与构建阶段。
- [ ] 窄测试、消费者测试、版本核对和原版视觉抽样通过。
- [ ] 已完成但未人工评审与已评审状态分别报告；满足完整 gate 才算模块完成。

## Open questions

无待选择的范围问题。待评审本规格的绘制所有权与静态状态契约；缺少的版本证据
和原版客户端截图列为验收依赖，不把它们删除或默认标记通过。

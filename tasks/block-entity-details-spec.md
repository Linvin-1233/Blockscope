# Spec: block-entity-details

**状态:** 已批准（2026-12-26）  
**模块:** `block-entity-details`  
**能力图:** [实体渲染](entity-rendering-capability-map.md)  
**依赖:** [block-entity-models](block-entity-models-spec.md)、`entity-materials`、
`text-rendering`、`item-models`

## Objective

完成方块实体在离线静态快照中可见的文字、图案、皮肤、书和展示物品。
目标版本为 1.20–1.21.11 与 26.1–26.3 并集；不是只完成普通告示牌或只覆盖私有样本。
不包含不可见容器库存、tick、粒子、网络皮肤查询或完整光照模拟。

## Existing behavior

普通立式/墙式告示牌已读取现代 front_text/back_text 与旧 Text1–Text4，
通过共享文本模块布局。`entity-mesh/src/sign.rs` 是迁移/复用入口；
悬挂告示牌不能直接套用普通告示牌的行宽和位置。
其他类型的支持程度须逐类型审计，不能由 `block_entities` 数量推断细节覆盖。

## Scope

| 细节 | 必须实现的静态行为 |
| --- | --- |
| 普通/悬挂告示牌 | 正反面、四行、旧新文本组件、颜色、字体、发光文字外观、行宽/裁剪/朝向 |
| 旗帜/盾牌图案 | 颜色、旧新图案字段、有序 pattern 层、alpha 和 UV；共享图案资源解析 |
| 头颅/玩家头 | 各类型贴图；离线可获得 profile 资源或确定性默认皮肤；朝向由 models 提供 |
| 饰纹陶罐 | 四面 sherd 的槽位、材质资源、缺省砖面、版本化物品映射 |
| 讲台 | 保存的 Book 是否存在、书本打开角和页位置的静态规则；不显示不可见书中文字 |
| 附魔台 | 有来源的确定性静态书本相位；不伪造玩家距离或客户端动画状态 |
| 营火/灵魂营火 | 保存的可见烹饪物品、槽位、方向和原版展示上下文 |
| 可疑沙/砂砾 | 按已保存挖掘状态判断是否露出物品；不能泄露完全埋藏的库存 |
| 置物架等版本新增展示块 | 实际保存的可见槽、朝向、物品显示上下文 |
| 刷怪笼/试炼刷怪笼 | 实际可见展示实体的静态模型、缩放和保存变体；复用实体渲染 |
| 宝库 | 保存的可见展示物品和静态外观；不模拟开箱、奖励或随机切换 |
| 末地传送门/折跃门等特殊层 | 原版确定性静态 phase 的可见表面；不把任意透明面算完整支持 |
| 其他专用细节 | 由版本清单显式列出；仅静态可见内容，无可见细节也须有依据 |

信标/折跃门光束等依赖世界上下文的部分沿用 models 的缺上下文契约。
发光文字颜色/轮廓属于本模块，真实发光照明不在现有能力图范围。

## Provider contracts

- 输入是 models 解析过的只读类型/保存状态、版本、挂点及基础材质槽，不重新解析
  一套方块方向，也不在 DTO 中暴露 NBT 或内部缓冲区。
- 准备阶段统一收集物品栈、字体、图案/皮肤纹理和内部展示实体；网格阶段只能消费
  `ItemSnapshot`、`TextSnapshot`、实体及方块实体只读资源，不做 IO。
- 物品沿用现有 ItemStack 的旧 `Count/tag`、新 `count/components` 解析和非空规则；
  不把库存槽号当第三人称手持槽。每种 renderer 的 display context 和挂点矩阵
  必须独立核对，不用 FIXED 一种变换替代全部。
- 文字复用 `blockscope-text`；告示牌、悬挂告示牌、text_display 的布局约束分别保留。
  字体资源缺失产生诊断，不吞掉底板或其他细节。
- 图案按保存顺序绘制；旧新命名映射按版本维护，资源包覆盖遵循 AssetSource 优先级。
  只缓存实际用到的图案组合，不为每个相同图案实体生成整份贴图副本。
- 特殊物品 handler 缺失必须透传现有诊断，不能只注册名字或使用通用盒算成功。
  模型与 item special 共用几何/材质解析，避免旗帜、床、箱子等出现两套版本语义。
- 输出复用现有 quad、纹理 offset、bounds 和限制；文字/旗帜/物品不错误地 cull，
  多层表面避免 z-fighting，透明层规则与 CPU 渲染器一致。
- 内部展示实体不是 Scene 中新增的保存实体，不改变实体统计、Scene hash 或 region
  entities 列表。嵌套解析/准备/构建均需有界；循环或超限返回稳定诊断/限制错误，
  不通过递归构造整个临时 Scene 绕过预算。

## Offline profile and resource rules

1. 禁止因 NBT 中的 URL、profile 或纹理描述符发起网络请求。
2. 只使用用户提供的本地/连接资源库、资源包和已授权 jar 中可解析的皮肤资源。
   由网络 URL 指向但本地不存在的皮肤视为不可用，不猜测资产路径。
3. 按该版本原版规则选择确定性默认皮肤，并报告 profile 无法离线解析；
   不将缺失自定义皮肤宣称为真实皮肤视觉验收通过。
4. 不加载 NBT 指定的任意文件系统路径。图案、物品、字体和皮肤标识遵循现有
   资源标识验证，不能从资源包根目录越界读取文件。
5. 资源缺失的回退不能隐藏 coverage 缺口；未知 pattern/profile/物品的诊断分别统计。

## Saved state and unsupported context

只消费原版确实持久化并会影响该类型静态绘制的字段；旧字段名、现代组件以及
缺失/非法字段默认值均需版本证据。运行时状态（随机书页、计时、视线、玩家交互）
使用显式固定 phase，不读系统时间、不运行 AI、不推算游戏世界时间。

缺少上下文时保留可证明正确的基础几何并报告具体缺口，不能为了全绿统计生成
不存在的物品、书、图案或内部生物。无可见内容不是 malformed；合法空槽不诊断为
缺模型。真正需要资源但没有资源才记 missing。

## Tech stack and project structure

Rust edition 2024；复用当前 NBT、serde、TextRenderer、ItemRenderer、材质快照。
不新增依赖或 workspace crate。

- `crates/entity-mesh/`：按类型组拆分细节生产者，迁移 sign 入口。
- `crates/material/`：本地纹理、图案、离线 profile 资源及版本化选择。
- `crates/item/`：共用 item special handler 与物品上下文。
- `crates/text/`：仅真正通用的文本布局能力，不加入方块实体类型判断。
- 对应 `tests/`：合成 NBT/资源包与最终 mesh 回归。
- `xtask/`：扩展现有 fixture audit、gallery 和 version evidence。

## Code style

Rustfmt，snake_case/PascalCase；JSON 使用 schemaVersion 与 camelCase；
文件小于 800 行，标识符英文，注释只解释意图。

```rust
let item_snapshot = item_renderer.snapshot();
let text_snapshot = text_renderer.snapshot();
// 网格生产者共享快照，不在每个槽中重新加载资源。
```

## Diagnostics and audit

沿用 ENTITY_MESH 命名体系，区分 invalid state、unknown pattern、unavailable
profile、missing item/font/texture、missing special handler、missing context 和 limit。
定位包含 region、类型、坐标、记录索引和安全的字段路径；不输出书籍正文、profile
载荷或私有 NBT 全文。排序稳定。

扩展 fixture audit 以检查 block_entities 和关联方块状态；只有真实执行过的字段
路径可计为 consumed。认识 key 或忽略整个根 compound 不等于已实现其可见细节。
报告 registered / implemented / version verified / visually reviewed，空语料不能通过。

## Testing strategy

- 合成字体/有方向标记的贴图与物品模型，验证最终顶点、UV、颜色、纹理 ID 和层序。
- 普通/悬挂、立式/墙式、正反文字分别验证旋转、裁剪、多行、富文本和旧新字段。
- 图案验证保存顺序、16 色、重复层、透明洞、未知图案和资源包优先级。
- 陶罐四面使用不同合成颜色检验朝向和槽位，不只检查模型存在。
- 物品验证空/air/零数量、旧新组件、槽位、context、缺 snapshot 与 special。
- 离线皮肤验证有资源/无资源、默认 wide/slim 规则、非法标识及绝不联网；不能用
  测试网络请求替代禁止联网的契约。
- 嵌套内容验证有限预算、循环输入、独立版本、递归准备和构建全部受限。
- 同一资源、相同保存状态重复渲染得到相同 RGBA；缓存按内容与版本隔离。
- 私有 corpus 和孤立 witness 各留本地报告，原版客户端视觉参考独立评审。

## Commands

```text
cargo test -p blockscope-entity-mesh
cargo test -p blockscope-material
cargo test -p blockscope-item
cargo test -p blockscope-text
cargo test -p blockscope-cli --test signs
cargo fmt --all --check
cargo clippy -p blockscope-entity-mesh -p blockscope-material -p blockscope-item -p blockscope-text --all-targets -- -D warnings
cargo xtask entity-coverage
cargo xtask check
```

按类型使用窄测试；新增 audit/gallery 参数在实现时与帮助、文档一起验收。

## Boundaries

- Always：复用 shared font/item/profile 解析；无 IO 构建；限制嵌套与资源；记录版本来源。
- Ask first：新增依赖、公共协议变化、允许网络资产、放宽版本或精确度标准。
- Never：读取远程皮肤、提交私有数据或游戏资产、展示不可见库存、复制无许可证代码、
  用无操作 handler/近似盒通过覆盖率，或把自动截图标为人工 reviewed。

## Success criteria

- [ ] 目标版本并集所有静态可见细节有清单、实现、消费路径和独立回归。
- [ ] 普通/悬挂告示牌及其他细节使用正确几何挂点、上下文、字体和材质。
- [ ] 缺资源/上下文与合法空内容明确区分，不联网、不伪造内容、不超预算。
- [ ] 审计能发现未消费的可见状态，而非只认识 block entity id。
- [ ] CLI/服务/Worker/导出最终输出由集成规格统一验收。
- [ ] 版本证据与原版视觉评审完整后才标记模块完成；reviewed 不自动改变。

## Open questions

无新增范围选择；待评审离线 profile、静态 phase 和嵌套预算契约。
实际缺失的皮肤、版本 jar 或原版视觉参考属于验收依赖，不默认豁免。

# Spec: entity-integration

**状态:** 已批准（2026-12-26）  
**模块:** `entity-integration`  
**能力图:** [实体渲染](entity-rendering-capability-map.md)  
**依赖:** 全部实体模型模块、[block-entity-models](block-entity-models-spec.md)、
[block-entity-details](block-entity-details-spec.md)

## Objective

让已实现的实体和方块实体在所有承诺的输出中生效，并以可复现证据证明完整性。
默认开启，目标为 1.20–1.21.11 与 26.1–26.3 并集。注册 157 个 26.2 非玩家 ID
是历史清单证据，不是完整并集、变体、几何、版本或视觉门禁通过的证明。

## Current baseline

- CLI `prepare_scene` 已构建实体/物品/文字快照、追加实体页、合并纹理和 render bounds。
- 当前 `PreparedScene` 不保留实体 mesh statistics/diagnostics；manifest schema 为 1，
  已包含解析后的 entities/blockEntities 数量。
- serve 协议当前为 4；streamMesh 对实体或告示牌文字明确拒绝，不应静默丢细节。
- Worker 当前忽略方块实体 NBT，且仅构建方块 mesh；不能把 CLI 的成功当作 Worker
  已支持实体的证据。
- 普通箱子与告示牌已有几何/文字；必须保留已有回归并避免新旧层重复绘制。

## Scope and acceptance surfaces

| 消费者 | 完成条件 |
| --- | --- |
| inspect / validate / stats | 保留解析统计语义；可辨认实体与方块实体诊断，JSON 稳定 |
| materials | 方块、实体、物品、文字和方块实体材质的实际使用/缺失情况可见 |
| render / 多视角 | 合并纹理、实际几何 bounds、默认实体与方块实体层，无裁切 |
| animate / bench | 与静态渲染共用资源与几何语义，不遗漏附件，不模拟实体 tick |
| mesh OBJ/PLY | 包含普通实体、方块实体几何和可导出的细节；保留格式原有能力限制 |
| serve / supervise | 同输入与资源下与 CLI 输出一致；选项、错误、缓存键与协议同步 |
| Worker | 在现有硬限制内绘制同样内容，保留必要 NBT；超限明确失败而非降级丢层 |
| 审计/gallery/coverage | 实体、变体、方块实体、特殊物品、版本及人工评审分别报告 |

玩家沿用现有明确排除规则；modded/未知实体保留 fallback 与诊断，不纳入原版分母。

## Shared preparation contract

1. 不复制 CLI 编排到 Worker。把可复用的 Scene → 资源收集 → 不可变快照 → 几何
   组装路径放入已有合适的库边界，CLI/serve/Worker 仅提供资产、限制和输出适配。
   不建立反向依赖或第二个 renderer，不因集成新增 crate/依赖。
2. 资源收集同时覆盖普通实体附件和方块实体可见内容；预加载模型、字体和纹理，
   构建阶段无 IO。资源包优先级保持当前 AssetSource 契约。
3. PreparedScene/等价库结果保留合并 mesh/textures、渲染 bounds、实体与方块实体
   统计和稳定诊断。移动或借用结果，不复制纹理或整份 NBT。
4. 所有 geometry 使用同一世界/page 坐标和纹理 ID 空间；基础方块层的替换由
   models 的绘制所有权控制，不由调用端各自跳过。
5. 默认包含实体及方块实体细节。提出 `--no-entities` 和 `--no-block-entity-details`
   两个独立开关；服务/Worker 使用等价的 `includeEntities` 与
   `includeBlockEntityDetails`，均默认 true。关闭前者不关闭告示牌文字；关闭后者
   保留模型模块定义的基础方块几何，跳过依赖 NBT 的附加内容。
6. 现有 `--ignore-block-entity-nbt` 继续控制解析保留，与绘制开关不同。
   显式忽略 NBT 时基础模型仍可画；请求细节但数据不可用必须有诊断，不能伪称完整。
7. 每项准备和构建受现有 input/NBT、page、quad、vertex、texture、output 和 Worker
   预算约束。不得只限制最终 quads 而允许预加载或嵌套实体先耗尽内存。

## Streaming, DDA and GPU

- 保留纯方块场景当前 fast path。实体与方块实体补充层由同一完整性判断识别，
  不能只检查 `region.entities` 或 sign text。
- 支持的流式路径必须提前合并资源、提交基础/补充几何各一次，并使用完整 bounds。
  尚不能满足这一契约的路径明确拒绝或回退现有完整非流式 CPU 路径并说明原因，
  不能返回成功但遗漏内容。streamMesh 的不支持错误保持可识别。
- CPU exact 是静态参考；DDA 要消费所有补充层而不重复主体。billboard、透明、
  近共面和越出方块 bounds 的几何需要针对性测试。
- GPU 不支持某类 geometry 时保留当前显式 CPU fallback；报告实际 backend。
  不要求本模块实现新 GPU billboard 或重新设计自动后端策略。

## DTO, protocol, manifest and cache

- 保留既有解析 manifest schema 1 及其 block bounds、实体数量语义，不把渲染输出
  强塞入 Scene。渲染 JSON/服务结果使用单独的版本化 render report，包含实际
  backend、render bounds、渲染开关、实体/方块实体统计与诊断。
- 如实现发现必须改变既有 manifest 字段/语义，需先评审 schema 升级，不静默改写。
- serve 从协议 4 升级至 5，作为新增默认细节、开关和报告的契约边界；所有已知
  supervise/客户端、help、文档及协议断言在同一切片迁移，不留旧字段别名/shim。
  不认识协议 5 的客户端须明确拒绝或按既有握手规则失败，不能误读 page 布局。
- DTO 只含稳定摘要、坐标、版本、计数与诊断，禁止序列化 Arc、快照缓冲区、私有
  NBT 全文或原始纹理数据。JSON 命名沿用 camelCase。
- Scene hash 继续描述解析内容；模型修复不改变输入 Scene hash。只有改变其序列化
  内容/算法契约时才提升现有 hash 格式标识，并迁移所有调用者。
- 渲染缓存键另包含渲染选项、两类开关、资产内容身份、模型/catalog 版本及 render
  report 版本；仅用 input/scene hash 不足以区分资源或模型变化。
- 诊断顺序固定；同一错误不在资源、网格和服务层重复累计。全局限制错误失败请求，
  单类型缺资源保留已声明的 fallback 和精确诊断。

这些是待批准的公共接口变化；当前代码不会因为本规格文件存在而自动升级协议。

## Completion and evidence gates

完整分母由显式版本注册表并集确定，包含普通模型、变体、特殊实体、特殊物品和
方块实体。相同几何跨版本可共享，但每条共享声明须有证据。

- ordinary / registered / implemented / version verified / visually reviewed 分开统计；
  缺 handler、近似模型或有名字无实现的分支不能算 implemented。
- reviewed 只能在几何/UV 自检和原版视觉抽样通过后人工设置；CI、导入、gallery、
  本地重复 RGBA 比较均不能自动设置或替代人工评审。
- 每个 renderer/变体分支至少有独立可见 witness；重叠实体的私有大场景不是所有
  模型的独立验收。无可见几何的原版类型使用有来源的状态验收。
- 报告记录输入/资源/二进制身份、版本、相机、选项、诊断和状态；私有图片/资产不入库。
- 缺版本 jar、客户端视觉参考或离线自定义皮肤时记录具体未满足项，不宣称全量完成。
- 保持已批准的 100% 实体/变体覆盖且方块实体全部细节完成的发布门禁，不加预算豁免。

## Tech stack and project structure

Rust edition 2024，现有 serde/CLI、scene/entity/material/item/text/entity-mesh/render、
worker 与 xtask；不引入平行服务协议或新的构建体系。

- `crates/entity-mesh/` 及现有库：共享准备、统计与诊断结果。
- `crates/cli/src/runtime.rs` 及 commands：统一准备与输出。
- `crates/cli/src/serve.rs` 和 supervise 调用端：协议 5、DTO、cache、错误。
- `crates/worker/`：有界资源与几何准备、查询选项和 render report 接口。
- `crates/scene/`：保留解析 manifest/hash，不混入运行时资产状态。
- `xtask/`、对应 crate tests、现有 docs：审计、版本证据、golden 与用户说明。

## Code style

Rustfmt，snake_case 函数，PascalCase 类型，serde camelCase；每个文件小于 800 行，
已超限文件增加能力时按职责拆分，不顺带大规模重排无关代码。

```rust
let render_bounds = Some(entity_mesh.bounds);
entity_mesh.append_to(&mut mesh);
// 解析 bounds 不变；相机使用合并后的实际几何 bounds。
```

## Testing strategy

- 合成 NBT → parse → collect → prepare → mesh → PNG/OBJ/PLY 的端到端测试；普通实体、
  方块实体、只有细节、air-only 加场外实体、混合场景分别覆盖。
- 两个开关四种组合、缺省值、忽略 NBT、旧新 item stacks、版本选择、缺/坏资源、
  unknown entity、非法参数和限制边界均运行测试。
- CLI/serve/supervise/Worker 对同输入、资源、选项验证实际内容和 RGBA；协议 JSON
  断言覆盖新增结果、开关与版本迁移，不仅断言返回成功。
- 导出检查最终世界顶点、UV/纹理引用、透明度及 bounds，不能只断言文件非空。
- 流式拒绝/回退、DDA supplemental、GPU CPU fallback 分别验证不丢内容且不重复。
- 缓存验证只改变装备、姿态、文字/图案、资产或开关时不会命中旧结果；解析
  Scene hash 的既有性质测试保留。
- Worker 按其现有硬限制验证准备/构建/输出峰值；不能靠移除限制、默认跳过 NBT
  或丢弃实体过关。共享代码须通过 wasm 静态检查。
- 先运行改动与调用端窄测试；发布集成时跑仓库门禁。真实 corpus 和原版视觉参考
  仍按现有计划单独验收，不重复大规模慢基准。

## Commands

```text
cargo test -p blockscope-cli --test entity_data
cargo test -p blockscope-cli --test signs
cargo test -p blockscope-cli --test dropped_items
cargo test -p blockscope-cli --test serve
cargo test -p blockscope-cli --test supervise
cargo test -p blockscope-scene --test manifest
cargo test -p blockscope-scene --test hash
cargo test -p blockscope-worker
cargo clippy -p blockscope-worker --target wasm32-unknown-unknown -- -D warnings
cargo xtask entity-coverage --require-complete
cargo xtask entity-version-check --version 1.20.1 --require-complete
cargo xtask check
```

coverage 目前尚不满足不是允许降低门禁的理由。新增类型/调用端测试按实现计划
加入相应 crate，并在迁移后运行，不能仅运行上述历史测试代替新能力验收。

## Boundaries

- Always：共享管线、版本化协议、完整限制、稳定诊断、私有证据留本地、保留用户改动。
- Ask first：协议/manifest/hash 的本规格外破坏性变化、新 crate/依赖、改变版本或门禁。
- Never：静默丢实体/文字/物品、假成功/空 handler、复制无许可证代码、提交游戏资产、
  自动更新 golden/人工 reviewed、跳过测试或移除 Worker 限制来宣布完成。

## Success criteria

- [ ] 所有承诺消费者包含相同实体与方块实体可见内容、纹理及正确 render bounds。
- [ ] 开关、NBT 保留、错误、统计、诊断与缓存契约一致；协议及调用端同步迁移。
- [ ] 纯方块 fast path 不受影响；其他后端/流式不丢层、不重复几何。
- [ ] Worker 受限路径和 wasm 检查通过，无仅 CLI 可用的隐藏功能差异。
- [ ] 完整并集的实现/版本/视觉证据和 100% 覆盖门禁通过后才宣称实体支持完成。

## Open questions

待评审公共开关、独立 render report 与 serve 协议 5 三项决策。范围已确认包含
方块实体；视觉评审及缺少资源的证据仍是门禁，不由本规格默认豁免。

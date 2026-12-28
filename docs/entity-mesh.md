# Entity Mesh

`blockscope-entity-mesh` 把 `ResolvedEntity`、实体材质、物品和文本快照转换为
page-local `Quad`，并追加到方块 `Mesh`。它负责静态实体几何、世界变换、附件、
展示实体、billboard、纹理合并和渲染包围盒。模型族及变体数据由实体 catalog 提供。

## API

```rust
let entity_materials = EntityMaterialSet::open(source.fork()?)?;
let snapshot = entity_materials.snapshot(&scene);

let mut mesh = build_block_mesh(&scene, materials_snapshot.as_ref())?;
let mut entity_mesh = build_entity_mesh(
    &scene,
    &EntityMeshInputs {
        materials: materials_snapshot.as_ref(),
        entities: &snapshot,
        items: Some(&item_snapshot),
        text: Some(&text_snapshot),
        specials: &SpecialEntityRegistry::default(),
        limits: EntityMeshLimits::default(),
    },
)?;
let render_bounds = entity_mesh.bounds;
entity_mesh.append_to(&mut mesh);
let textures = entity_mesh.textures; // material + entity + item + text
```

- `EntityMesh` 构建后不可变、`Send + Sync`、无 IO、无锁。
- `append_to` 把实体 page 追加到方块 mesh，并更新 page/quad/vertex/layer 统计。
- `textures` 是合并纹理集；方块、实体、物品、文本 quad 共用它。
- `render_bounds` 是 `scene.bounds` 与实体几何的并集；CLI 写入
  `RenderOptions.render_bounds`，相机覆盖场景外实体。

## Geometry

实体空间：Y 向上，脚底 `y = 0`，1 单位 = 1/16 方块。

- `parts`：部件层级、pivot、静态 rotation、pose bindings、隐藏部件、scale。
- box 使用 vanilla box-unwrap UV；`mirror` 反射 X 顶点并反转多边形绕序，
  保留顶点与 UV 的配对，同时交换东西图集面；它不等于逐面翻转 U。`inflate` 扩张六面，
  负值表示收缩。UV 展开使用膨胀前的尺寸，不随 inflate 拉伸；零厚度平面保留
  两个相反朝向的有效面，线、点和非有限/反向边界不生成无效 quad。
  Y-up 转换同时交换原始 DOWN/UP 面与顶面/底面的对应关系，UV 跟随原始顶点。
  整体渲染缩放应放在 `PartsVariant.scale`，避免改变 box 尺寸所决定的 UV 展开。
- 每 box 可指定 `layer`；否则按贴图 alpha 选择 Opaque/Cutout/Translucent。
- 根变换：

```text
T = translate(region.origin + entity.local_pos)
  * translate(family.translation)
  * scale(pose.scale)
  * rotate_y(180 - yaw)
  * scale(1/16)
```

- head 部件的 X 旋转额外减去 `pitch`。
- 实体 quad 不设 cullface，AO 固定 3；parts 使用 shade。

## Model Kinds

| Kind | 行为 |
| ---- | ---- |
| `parts` | 部件/box/UV/姿态；支持 item/block/text 附件 |
| `block` | `falling_block` 方块模型，居中 `(-0.5, 0, -0.5)` |
| `item` | 掉落物 GROUND、物品展示框 FIXED、展示框旋转和占位框体 |
| `painting` | motive 尺寸的正反面画布，facing 0–3 |
| `billboard` | 面向相机的 sprite |
| `display` | item/block/text 展示实体与 NBT transformation |
| `special` | handler 注册表；未注册时洋红占位盒 |

### Display

`transformation` 组合为 `T * L * R * S`；四元数长度 0 时回退 identity。
`fixed` 使用实体 yaw/pitch；`vertical` / `horizontal` / `center` 设置
`Quad.billboard`。

- `item_display`：先绕 Y 旋转 180°，再应用 item display transform 和 NBT
  transformation。
- `block_display`：方块模型单位转换后应用 transformation。
- `text_display`：`TextSnapshot::layout` 的像素坐标转换为
  `0.025` 方块/像素，背景在 `z = -0.00025`。

## Dropped items

`minecraft:item` 从 `Item` 读取旧 `Count/tag` 或新 `count/components` 栈，
使用 ground display context；与展示框的 fixed 和 item_display 上下文分开。
按数量 `1 / 2–16 / 17–32 / 33–48 / 49+` 生成 `1 / 2 / 3 / 4 / 5` 份网格，
薄物品沿深度堆叠，立体物品使用固定偏移。hover 固定在 bob/spin 的静态零相位，
不执行 tick、不读系统时间；固定偏移不等同于原版 seeded jitter 的逐像素结果。

缺失、非法、非正数量或 air 栈不生成几何。特殊物品缺少实际几何 handler 时产生诊断；
仅注册 handler 名称不代表该网格路径能绘制对应模型。

### 掉落物验证记录

26.2 本地 JAR 的苹果和石头测试覆盖了 collection → prepare → textured mesh 及
stack copies。该结果未覆盖全部版本、全部特殊物品几何或人工视觉验收。
CLI 的合成 air-only litematic 测试覆盖了旧/新栈格式、builtin 注册、
连续运行 PNG 字节一致性及区域边界外掉落物的可见性。

可选压力测试使用了 96 个 region、196,147 个 count=1 的掉落物（苹果、钻石、泥土、
绿宝石、金锭、铁锭、红石、石头），通过 `--force-limits` 完成渲染。实体网格预算
使用强制 mesh 预算；该次 1024px 输出约 27 秒、4096px 输出约 36 秒，
产生 550 万三角形，未出现洋红缺纹理回退。测试需要
`BLOCKSCOPE_STRESS_LITEMATIC` 和 `MINECRAFT_CLIENT_JAR`。
这些记录不构成原版视觉一致性或其他输入的性能保证。

## Billboard

`Quad.billboard` 有 `None`、`Vertical`、`Horizontal`、`Center`。CPU 投影按
相机 right/up 重新定向；GPU 后端遇到 billboard 时回退 CPU。所有方块 quad
默认 `None`，因此方块输出不变。

## Attachments

`PartsVariant.attachments` 在部件变换后应用：

- item：默认 `ItemDisplayContext::Fixed` + `TransformSpec`；可选
  `itemContext: "third_person_right_hand"` / `"third_person_left_hand"` 使用
  对应的第三人称物品显示变换和原版手持层偏移，再跟随手臂部件。
- block：居中到 attachment 原点
- text：`TextSnapshot` 布局和 0.025 比例

物品 display 变换按 `T * RX * RY * RZ * S * T(-0.5)` 组合，平移不被缩放，
左手按原版翻转 X 平移和 Y/Z 旋转。`ItemRenderContext::for_stack` 从保存的
`Charged` / `charged_projectiles` 派生已装填箭/烟花模型，不启动使用动画。
附件会设置 holder type，并使用合并后的纹理 offset。缺失 snapshot 或物品模型时，
只跳过受影响的附件并产生诊断。

## Textures

`TextureSet::append` 按 material → entity → item → text 顺序合并，返回 ID
offset。实体/物品/文本 quad 在生成时加上对应 offset；方块 quad 保持原 ID。
`TextureSet::fork` 重建文件系统层，供实体/物品/文本渲染器共用同一资源包。

`EntityTexture.optional` 表示该槽在当前变体中有意不存在（例如村民等级 0
的 overlay）。引用可选缺失槽的 box 不生成几何，也不计入
`missing_textures`；普通缺失贴图仍回退纯色并诊断。

## Fallbacks

| 情况 | 结果 |
| ---- | ---- |
| 未知实体 | fallback family + 洋红 |
| 已知实体缺模型/贴图 | fallback family/中性灰 |
| 缺 block state | 洋红方块 + 诊断 |
| 缺 item stack/model | 跳过附件/物品 + 诊断 |
| 缺 text snapshot/font | 跳过文本 + 诊断 |
| 缺 special handler | 洋红占位盒 + 诊断 |

## CLI Integration

- `render` / `mesh` 使用共享 `prepare_scene`，方块 mesh 后追加实体 page。
- 非流式渲染使用合并纹理和实体 render bounds。
- 场景含实体或告示牌文字时 `render` 自动关闭 page streaming，保证细节一起渲染；
  `serve` 的 `streamMesh` 对这些场景返回明确错误。
- `animate` / `bench` / `serve` 使用 `PreparedScene.textures` 和
  `render_bounds`。
- `mesh` 命令没有资源包时实体使用颜色回退，但仍写入 OBJ/PLY。

## Support Boundaries

- 模型来源、版本记录和基础几何验证范围见 [Entity Catalog](entity-catalog.md)；
  基础几何审计不等于静态姿态、附件或最终图像验收。未获用户逐项批准的模型保持
  `reviewed: false`。
- 假人支持 wide/slim 模型和本地 profile 资源引用；无法离线解析的 profile
  产生诊断，不下载远程皮肤。
- 灾厄村民默认使用交叉手臂；掠夺者按保存的装备选择独立垂臂或静态持弩姿态，
  幻术师启用帽子。瞬时攻击、装填和庆祝动画不由保存数据推断。
- `SpecialEntityRegistry::default()` 为空；调用方可显式注册几何 handler。
  `leash_knot` 使用 parts family，不依赖该注册表。
- 普通及悬挂告示牌支持正反面文字；各版本方块实体几何、状态和材质的验收范围
  独立于实体 ID 覆盖率。
- `vertical` / `horizontal` billboard 使用相机基向量近似，尚无逐实体校准结论。
- 草/树叶 tint 使用固定 plains 颜色，不读取生物群系 colormap。

## Commands

```powershell
cargo test -p blockscope-entity-mesh
cargo test -p blockscope-render billboard
cargo xtask check
```

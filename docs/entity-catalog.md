# Entity Catalog

`blockscope-entity` 是实体渲染的注册表和模型数据层。它把 Scene IR 中的
`Entity` 解析为 `ResolvedEntity`，但不加载贴图、不生成 quad、不渲染。

## 数据文件

```text
crates/entity/data/versions.json
crates/entity/data/entities/humanoid/zombie.json
crates/entity/data/entities/humanoid/skeleton.json
crates/entity/data/entities/humanoid/villager.json
crates/entity/data/entities/humanoid/illager.json
crates/entity/data/entities/humanoid/piglin.json
crates/entity/data/entities/animal.json
crates/entity/data/entities/monster.json
crates/entity/data/entities/misc.json
crates/entity/data/models/humanoid.json
crates/entity/data/models/humanoid/humanoid.json
crates/entity/data/models/humanoid/zombie.json
crates/entity/data/models/humanoid/skeleton.json
crates/entity/data/models/humanoid/villager.json
crates/entity/data/models/humanoid/illager.json
crates/entity/data/models/humanoid/piglin.json
crates/entity/data/models/humanoid/mannequin.json
crates/entity/data/models/animal/cow.json
crates/entity/data/models/animal/pig.json
crates/entity/data/models/animal/chicken.json
crates/entity/data/models/animal/sheep.json
crates/entity/data/models/animal/horse.json
crates/entity/data/models/monster/creeper.json
crates/entity/data/models/monster/spider.json
crates/entity/data/models/monster/enderman.json
crates/entity/data/models/misc.json
```

所有文件带 `schemaVersion`，字段使用 camelCase，未知字段会被拒绝。数据在编译期
通过 `include_str!` 嵌入，加载时做完整校验。

## Entity Type

```json
{
  "id": "minecraft:armor_stand",
  "versions": { "min": 3463, "max": null },
  "category": "misc",
  "dimensions": { "width": 0.5, "height": 1.975 },
  "defaultVariant": "default",
  "variants": [
    {
      "id": "default",
      "model": {
        "kind": "parts",
        "family": "armor_stand",
        "textures": ["entity/armorstand/wood"]
      },
      "reviewed": false,
      "sourceVersion": "1.20"
    }
  ]
}
```

- `versions.min` / `versions.max` 是 Minecraft data version，包含端点。
- 26.1、26.2、26.3 使用同一实体契约：26.2 记录覆盖 4786..5023。
- 同一 id 可以有多个不重叠的版本范围，用于更早版本的模型变化。
- `defaultVariant` 必须存在、不能带 `when`，并且必须是变体列表的最后一项。
- 非默认变体必须带 `when`，否则永远不可达。

## Model Kinds

| Kind        | 描述                                              |
| ----------- | ------------------------------------------------- |
| `parts`     | 部件树 + box + UV                                  |
| `block`     | 从 NBT 读取方块状态，交给 block catalog            |
| `item`      | 从 NBT 读取物品栈，交给 item model 管线            |
| `painting`  | motive 贴图 + 尺寸                                 |
| `billboard` | 单面/十字面贴图                                    |
| `display`   | 方块/物品/文本展示实体 + transformation           |
| `special`   | 由代码 handler 实现的特殊模型                      |

## Model Family

```json
{
  "id": "armor_stand",
  "textureSize": [64, 64],
  "translation": [0, 0, 0],
  "parts": [
    {
      "name": "head",
      "pivot": [0, 19, 0],
      "boxes": [
        { "from": [-2, 19, -2], "to": [2, 25, 2], "uv": [0, 0] }
      ]
    }
  ],
  "pose": {
    "headPart": "head",
    "partBindings": [
      { "part": "head", "source": "Pose.Head" }
    ]
  },
  "reviewed": false,
  "sourceVersion": "1.20"
}
```

- 坐标单位是 1/16 方块；`pivot` 和 box 都在模型空间。
- `textureSize` 是默认图集尺寸；可选 `textureSizes` 按纹理槽覆盖，例如 Breeze
  使用 `"textureSizes": { "2": [128, 128] }`，基础/眼睛仍使用 32×32。
  覆盖只影响 UV 归一化，不改变 cuboid 尺寸；零尺寸会被拒绝。
- `translation` 是 root 缩放之后的方块单位偏移。ghast/elder 使用未缩放的 box
  与变体 `scale` 保留原始 UV 尺寸，再应用 baked root 的残余 Y 偏移。
- `pose.numericScaleBindings` 对整数 NBT 执行 `clamp(value + offset)` 后的
  `value * multiplier + addend`，再乘入模型 scale；缺失/错误类型使用 `default`。
  offset 使用饱和整数加法；clamp 必须有序、区间端点缩放必须为有限正数。
  slime/magma 使用保存 `Size + 1` 并限制到 1..127；26.2 phantom 使用小写
  `size`、0..64 和 `1 + 0.15 * size`，旧版大写字段单独分版本注册。
- `rotation` 是 XYZ 欧拉角，单位度。
- `scale` 默认 `[1,1,1]`，在部件 pivot 周围缩放并继承到子部件，不改变 box 的
  UV 展开尺寸。必须有限且非零；负轴用于精确 renderer 反射，网格同步修正顶点/UV
  绕序和逆转置法线。小盔甲架由真实 head 0.75 / 其他部件 0.5 缩放表示。
- `texture` 是变体 `textures` 数组的下标。
- `PartsVariant.textureTints` 可为每个贴图槽覆盖 tint；长度不能超过 `textures`。
- box 的 `uvScale` 默认 `[1,1]`，按原版 `CubeDefinition` 缩放图集归一化分母，
  不缩放几何或原始展开尺寸；分量必须有限且大于零。
- box 的 `visibleFaces` 默认六个 `true`，顺序为 Y-up 的
  down/up/north/south/west/east，在 X 镜像之前选择面；不会为原版单面补背面。
- `inflate` 可为负值表示收缩（例如女巫的痣）；`mirror` 交换 X 边界并反转
  顶点/UV 配对，东西图集面随之互换，不是对每个原面单独翻转 U。
- `visibleWhen` 使用与变体相同的谓词 DSL。
- `pose.partBindings` 从 NBT 读取三元素列表作为部件旋转；缺失时使用 `default`。
- `pose.fixedRotations` 是按部件名固定的静态旋转（度），不依赖 NBT；
  `partBindings` 同名项会覆盖它。
- `pose.hiddenParts` 固定隐藏指定部件；名字必须存在于模型族中，默认空集。
  类型化实体状态可在解析后选择可见部件，例如掠夺者启用独立手臂。
- `pose.visibilityBindings` 的 `missingVisible` 决定字段缺失时是否可见。

## Texture Selectors

`PartsVariant.textureSelectors` 可以按 NBT 标量选择某个贴图槽的路径，用于
村民职业/类型/等级、外层和 overlay，而不必为每个材质复制几何变体：

```json
{
  "textures": ["entity/villager/type/plains", "entity/villager/profession/nitwit"],
  "textureSelectors": [
    {
      "slot": 0,
      "source": "VillagerData.type",
      "cases": { "desert": "entity/villager/type/desert" },
      "default": "entity/villager/type/plains"
    },
    {
      "slot": 1,
      "source": "VillagerData.profession",
      "cases": { "farmer": "entity/villager/profession/farmer" },
      "default": "entity/villager/profession/nitwit"
    }
  ]
}
```

- `slot` 必须小于 `textures` 长度；同一槽只能有一个 selector。
- `source` 是 NBT path；byte/short/int/long/string 会转成字符串匹配。
- 字符串 case 同时接受 `minecraft:tabby` 和 `tabby` 两种写法。
- 可选 `mask`/`shift` 对整数 NBT 先做位域提取，例如马的 `Variant`
  使用低 8 位选择毛色，纹路位不污染毛色 case。
- `default` 省略或为 `null` 时，未匹配的槽在该实体上不存在；引用该槽的
  box 会被跳过，不产生缺失贴图诊断。
- selector 结果计入 material key，不同职业/等级不会复用错误材质。
- `textureTints` 仍按槽位应用。

`textureOverlays` 会用另一个贴图槽重绘整个模型，几何和 UV 不变：

```json
{
  "textures": ["entity/horse/horse_black", "entity/horse/horse_markings_white"],
  "textureSelectors": [
    { "slot": 0, "source": "Variant", "mask": 255, "cases": { "4": "entity/horse/horse_black" } },
    {
      "slot": 1,
      "source": "Variant",
      "mask": 4294967040,
      "shift": 8,
      "cases": { "1": "entity/horse/horse_markings_white" }
    }
  ],
  "textureOverlays": [{ "texture": 1 }]
}
```

没有 `default` 的 selector 在未命中时表示该槽位按设计缺失，fixture audit
不会把这种可选覆盖层视为未覆盖值。

## Versioned Texture Aliases

26.2 的实体贴图目录在旧版本中大量使用扁平路径，例如：

```text
26.2: entity/bat/bat                 -> 1.20.1/1.21.11: entity/bat
26.2: entity/sheep/sheep_wool        -> 1.20.1: entity/sheep/sheep_fur
26.2: entity/chicken/chicken_temperate
                                      -> 1.21.10+: entity/chicken/temperate_chicken
```

`data/texture_aliases.json` 按 data version 保存这些别名。material 解析时在
加载贴图前应用别名，`EntityMaterialKey` 也包含 `data_version`，避免同一
snapshot 内跨版本复用错误材质。

`entity-fixture-audit --jar` 会用真实 client jar 检查所有已解析实体材质路径，
并把缺失贴图按 ID/variant/path 报告。当前结果：

- 1.20.1 fixture + 1.20.1 jar：0 个缺失实体贴图
- 同一 fixture 强制 data version 4671 + 1.21.11 jar：0 个缺失实体贴图
- 同一 fixture 强制 data version 4903 + 26.2 jar：0 个缺失实体贴图

1.20.1、1.21.11、1.12.2 的原始 jar 是未重映射的官方 client jar；26.2-Fabric
已经带可读类名。资源路径和 data version 可以直接验证，但模型反射需要先重映射。

本地重映射流程（产物只放临时目录，不提交）：

```powershell
# 1. 官方 mappings 的 class 行是 named -> obf，ART 需要 --reverse
java -jar AutoRenamingTool-all.jar `
  --input 1.20.1.jar --output 1.20.1-remapped.jar `
  --map 1.20.1-client.txt --reverse --ann-fix --ids-fix --src-fix

# 2. 从该版本 version.json 的 libraries[].downloads.artifact 下载 matching libs
cargo xtask entity-model-layer `
  --jar 1.20.1-remapped.jar --layer SHULKER --libraries <1.20.1-libs>
```

`ModelDump` 对缺少 `xScale`/`yScale`/`zScale` 的旧 `PartPose` 使用 1.0 默认值。
本地已用同样流程重映射 1.20.1 和 1.21.11。1.20.1 与 1.21.11 的层通过
`entity-model-audit --version 1.20.1` 逐族比较；12 个 1.20.1 专用族和 18 个
跨版本族在该表中与 baked layer 完全一致。其余依赖 renderer 级 root scale、
透明包装部件或 renderer 级贴图偏移的族（马/驴/骆驼、北极熊、猫、青蛙、嗅探兽、
弹射物）改用原始 1.20.1 与 1.21.11 dump 对比，不在该表中强行归一化。

1.20/1.21.11 旧版几何放在 `data/models/legacy_1_20/` 和
`data/models/legacy_1_21_11.json`，对应实体记录放在
`data/entities/legacy/`。版本窗口按实测结果切分：

- 1.20.1 与 1.21.11 几何相同、但 26.2 改动的族：3463-4671（axolotl）。
- 1.20.1 与 1.21.11 也不同的族：3463-3465（arrow/spectral_arrow、bat、camel、
  chicken、cow/mooshroom、hoglin/zoglin、parrot、pig、pufferfish medium、
  rabbit、salmon、wolf），并为这些 ID 增加 4671 的 1.21.11 记录。1.21.11
  rabbit 使用独立的 `rabbit_1_21_11` / `rabbit_baby_1_21_11` family。
- 其余 1.20-1.21.11 稳定的 ID 直接复用 26.2 族，记录窗口为 3463-4671。

1.20.1 的 cow、pig、chicken、mooshroom、hoglin、zoglin、cat、ocelot、fox、
goat、panda、polar bear、turtle、axolotl、wolf、sniffer 幼体已经按 1.20.1
`AgeableListModel` / `AgeableHierarchicalModel` 参数烘焙到
`legacy_1_20/baby_*.json`：头部/身体分组、缩放和偏移都直接写入 cuboid 坐标，
不再借用 26.2 baby 几何。cat、ocelot、fox、goat、panda、polar bear、wolf、
turtle 的预测 pivot/scale 与 1.21.11 对应 `*_BABY` baked layer 完全一致。
`entity-model-baby` 会从 1.20.1 模型类反射出分组路径和参数，供该转换复现。

已知剩余差异：1.20.1 的 127 个 family 已验证，矩阵缺口为 0；但以下内容不在
该矩阵范围内：`reviewed` 仍为 0（无视觉验收）；运行时动画、坐/躺姿态、马铠、
成年 donkey/mule 的鞍/箱覆盖层、warden 的自发光 shader、wither 的加法 shader、
船的 water patch、部分 1.21.11 baby 仍使用 26.2 几何、箭矢双平面 quad 的精确
朝向，以及 49 类方块实体。矩阵只证明 1.20.1 基础几何和记录选择，不等于最终
渲染或视觉验收。

## Predicates

物品附件可设置 `itemContext` 为 `fixed`（默认）、`third_person_right_hand`
或 `third_person_left_hand`。手持上下文包含原版手持层放置；`TransformSpec`
是其额外局部变换，不能再次手动添加同一手持偏移。解析后的 humanoid 装备
附件选择旧版 `HandItems` 或新版 `equipment`，存在后者时优先使用后者。

```json
{ "path": "Variant", "eq": 0 }
{ "path": "Profession", "in": ["minecraft:farmer", "minecraft:librarian"] }
{ "path": "IsBaby", "exists": true }
{ "path": "Age", "lt": 0 }
{ "path": "PuffState", "gte": 2 }
{ "all": [{ "path": "Sheared", "eq": false }, { "path": "Color", "eq": 0 }] }
{ "any": [ ... ] }
{ "not": { ... } }
```

- 路径支持 `Rotation[1]`、`Pose.Head`、`HandItems[0].id`。
- `eq`/`in` 数值按 `f64` 比较，字符串精确比较，Byte 的 0/1 可比较布尔值。
- `lt` 是严格数值上界，`gte` 是包含边界的数值下界；边界必须有限，
  非数值或非有限 NBT 不匹配。
- 路径缺失时 `exists` 为 false，`eq`/`in`/`lt`/`gte` 不匹配。
- 动物 baby 兼容 `IsBaby=true` 或保存的 `Age<0`；`Age=0` 和繁殖冷却正值仍为成人。
- 变体按声明顺序匹配，第一个命中生效。

## Resolution

`EntityCatalog::resolve(entity, data_version)`：

1. 按 id 查找版本条目；选择包含 `data_version` 且 `min` 最大的条目。
2. 没有匹配范围时选择最近的较低版本，并设置 `version_fallback`。
3. 按顺序匹配变体；没有命中时使用默认变体并设置 `variant_fallback`。
4. 未知 id 使用通用盒模型，`known = false`。
5. `parts` 变体解析到模型族；其他 kind 只返回描述符。
6. 解析静态姿态：`Rotation`、部件绑定、可见性、缩放。
7. 解析类型化 `EntityState`：同一模型内部会改变渲染语义的 NBT 字段，
   例如经验球的 `Value`/`Age` 和 interaction 的保存尺寸。

## Typed State

`EntityState` 不属于 variant：variant 决定模型/贴图，state 决定同一模型内部的
渲染值。它目前覆盖经验球、熔炉矿车、interaction 和 attachment 数值状态，
后续继续吸收其余 NBT 视觉字段。

- `ExperienceOrb` 保存 `Value`、`Age`，并按 vanilla 阈值映射到 4x4、
  16px 网格中的 11 个 sprite。billboard 直接使用该 sprite 的 UV 子矩形。
- `Interaction` 保存 `width`、`height`、`response`；解析后的
  `ResolvedEntity.dimensions` 使用保存尺寸，缺失时为 vanilla 的 1x1，
  而不是 registry 中的 0x0。
- `Pillager` 从旧版 `HandItems` 或新版 `equipment.mainhand/offhand` 判断
  是否持有非空弩；隐藏抱臂部件，使用独立垂臂或静态持弩角度，并跟随头部
  pitch。不重建瞬时攻击/装填动画；读取装备来选择姿态不代表已渲染手持物。
- 经验球贴图路径按版本拆分：旧路径 `entity/experience_orb` 用于 1.20-1.21.11，
  26.1/26.2/26.3 使用 `entity/experience/experience_orb`。
- `entity-fixture-audit` 通过 `EntityState::nbt_paths()` 识别这些字段，
  不会把已解析状态误报为未消费 NBT。
- block attachment 的 `source` 是数值标记而不是方块状态时，会使用
  `defaultState`；雪傀儡用该规则在 `Pumpkin=true` 时给 head 部件挂上
  `minecraft:carved_pumpkin`，变换和缩放来自 vanilla `SnowGolemHeadLayer`。
- `FurnaceMinecart` 保存 `Fuel`，并通过 `EntityState::apply_block_state`
  在 attachment 的 `minecraft:furnace` 上设置 `lit`；block-state 收集和
  实际 meshing 使用同一套状态覆盖。
- `Shulker` 保存 `AttachFace` 和归一化 `Peek`。模型已按 26.2 baked layer
  的 `y_up = 24 - y_down` 重建；lid 使用 vanilla 的
  `8 - 8*sin((0.5+peek)*PI)` 枢轴抬升，`peek>0.3` 时叠加最多 PI/8 的
  Y 旋转。`AttachFace` 使用 26.2 的
  `attachFace.getOpposite().getRotation()` 转换到 Y-up，并绕
  `(0,0.5,0)` 方块中心铰点旋转。
- 区域云的 `Color`/`Duration`/`Particle`/`Radius`、尖牙 `Warmup`、
  烟花 `ShotAtAngle` 和掉落物 `Age` 也会进入类型化状态，但它们是动态、
  粒子或相机相关值，不单独生成静态模型。

## Coverage

```powershell
cargo xtask entity-coverage
cargo xtask entity-coverage --require-complete
cargo xtask entity-fixture-audit --litematic <file> --force-limits
cargo xtask entity-fixture-audit --litematic <file> --force-limits --json
cargo xtask entity-fixture-audit --litematic <file> --force-limits --jar <client.jar>
cargo xtask entity-fixture-audit --litematic <file> --force-limits --data-version 4671 --jar <client.jar>
cargo xtask entity-model-audit --jar <1.20.1-remapped.jar> --libraries <dir> --version 1.20.1
```

当前 26.2 基线：157/157 个非玩家唯一 ID、269 条版本记录（含 1.20.1/1.21.11
legacy 记录）、535 个变体、222 个 family、0 个缺失 special handler。`reviewed`
仍为 0，因此 `entity-coverage --require-complete` 会继续失败；26.2 ID 覆盖不等于
视觉、变体或旧版本验收完成。1.20-1.21.1 的 `boat`/`chest_boat`/`potion` 旧 ID 已单独注册；
1.20.1 的 124 个 fixture ID 现在都有 3465 覆盖记录，版本回退为 0。

`entity-fixture-audit` 直接读取真实投影实体 NBT，按 region 的 data version 解析，
并报告未知 ID、版本/变体回退、selector 未覆盖值以及模型没有消费的 NBT key。
本地 1.20.1 全实体投影结果：198,556 个实体、124 个唯一 ID、1 个 player 未知、
0 个 ID 走版本回退、0 个 selector 未覆盖值、0 个未消费 key。经验球
sprite、interaction 尺寸、雪傀儡南瓜、熔炉矿车燃料、马匹纹路、shulker
朝向/Peek 以及剩余动态/粒子/相机状态都已进入类型化解析。0 个未消费 key
不等于视觉验收：`reviewed` 仍为 0，且动态动画没有离线逐帧证明。

本地精确模型审计使用反射 dumper；需要 `javac`/`java` 和 26.2 的库目录：

```powershell
cargo xtask entity-model-dump --jar <client.jar> `
  --class net.minecraft.client.model.HumanoidModel `
  --method createMesh --width 64 --height 64 --libraries <dir>

cargo xtask entity-model-layer --jar <client.jar> `
  --layer VILLAGER --libraries <dir>

cargo xtask entity-model-baby --jar <1.20.1-remapped.jar> `
  --class net.minecraft.client.model.CowModel --layer COW --libraries <dir>

cargo xtask entity-model-audit --jar <client.jar> --libraries <dir>
cargo xtask entity-model-audit --jar <client.jar> --libraries <dir> --family villager_adult
cargo xtask entity-model-audit --jar <client.jar> --libraries <dir> --family cow_legacy --layers COW
cargo xtask entity-model-audit --jar <1.20.1-remapped.jar> --libraries <dir> --version 1.20.1
```

`entity-model-audit` 把 baked layer 归一化到 Y-up/脚底 0，与内置 family 逐项比较
纹理尺寸、部件树、pivot、rotation、box、UV、inflate 和 mirror；不一致时退出码
非零。`--layers` 用于临时比较单个 family；`--version 1.20.1` 运行提交在
`VERSION_AUDIT_SPECS` 中的 1.20.1 逐族表（12 个 legacy 族和 18 个复用族）。
映射表不是全 catalog 或全版本覆盖。
比较器会拒绝额外部件和未映射的纹理槽，并按容差做一对一 box 匹配。
比较器已比较 box 的 `uvScale` 和 `visibleFaces`。旧逐族 normalizer 仍对非单位
子部件 scale、多 root、root 自带 box 和缩放 root 下的 cube 明确报错；批量提取器
能保留这些层级，但不以生成 JSON 代替最终顶点检查。此前的 50-family 通过记录
不能替代这些检查。overlay 共享部件的完整变换等价性仍需最终顶点检查，审计成功不等于
最终网格、运行时姿态或人工视觉验收成功。非零 family translation 会明确报告不支持；
overlay rotation 始终比较，有旋转时也要求 pivot 一致，不能把绝对坐标相同视为变换等价。

### 本地批量提取与离线复核

```powershell
cargo xtask entity-sync --offline --jar <local-client.jar> `
  --libraries <matching-local-libraries> --profile 1.21.11 --output <new-empty-directory>
cargo xtask entity-sync --offline --validate-only <saved-output-directory>
```

命名类模式默认使用 `--profile named`；历史 ABI 显式支持 `1.20.1`、`1.21.10`、
`1.21.11`，配置必须与 JAR 内版本一致。提取时 `--offline` 必须同时提供本地 JAR 与依赖目录，
不会调用下载器；`--validate-only` 仅读取已保存候选，不启动 JVM。依赖 ABI 不匹配
会失败并保留日志及已读取的纹理尺寸，不会补装、模拟缺失类或移除版本检查。

每次在一个 JVM 中遍历全部注册模型层，包括方块实体层。`inventory.json` 保存原始
层级、局部变换、几何、变形、面选择、UV 与 UV 倍率；`texture-inventory.json`
保存本地 PNG 的尺寸。候选模型仍为 `reviewed=false`，不改写现有注册。
`extractor/` 的类文件、原始结果和日志保留用于复核。

历史配置暂不提取实体注册表：`entityRegistryAvailable=false` 时，空实体列表不表示
零缺失或零移除。原始层也不能证明构造器可见性、`setupAnim`、装备、材质选择、
保存状态与版本差异正确；这些仍需显式实现、定向测试和用户逐项最终视觉审阅。

`entity-model-layer` 读取 `LayerDefinitions.createRoots()` 的 baked layer，包含
原版的 baby transform、外层和 overlay，适合生成精确模型数据；`entity-model-dump`
仍用于直接调用单个模型类的 `createBodyLayer`/`createMesh`。
`entity-model-baby` 只在 1.20.1 上使用：它反射 `AgeableListModel` /
`AgeableHierarchicalModel` 的 head/body 分组和缩放参数，输出 JSON 供
`legacy_1_20/baby.json` 的烘焙脚本复现；它不修改游戏代码或资源。

库版本从官方 `26.2.json` 的 `libraries` 列表获取；仓库不提交 jar 或库文件。

报告包含实体数、变体数、模型族数、reviewed 计数、未 reviewed 条目和缺失的
special handler。`--require-complete` 是发布门禁；开发期允许未完成条目。

## Version Verification Matrix

`xtask/data/version_verification.json` 记录每个版本实际引用的 family 及其验证状态。
`version_fallback` 只说明实体有版本记录，不能说明 family 与旧版 baked layer 一致；
该矩阵补上这一层证据。

状态：

- `verified-match`：family 与该版本 baked layer 完全一致，`layers` 给出可审计层。
- `verified-legacy`：使用该版本专用 family，`layers` 给出生成来源。
- `verified-renderer`：通过 raw dump 或 renderer 变换验证，`evidence` 必填。
- `verified-no-geometry`：无几何实体（marker、interaction 等）。
- `explicit-gap`：已知未完成，`reason` 必填；计入 `gapBudget`。
- `unverified`：不允许；CI 直接失败。

```powershell
cargo xtask entity-version-check --version 1.20.1
cargo xtask entity-version-check --version 1.20.1 --require-complete
cargo xtask entity-version-audit --version 1.20.1 `
  --jar <1.20.1-remapped.jar> --libraries <dir>
```

`entity-version-check` 不需要 jar，已接入 `cargo xtask check` / `just check`：
新出现的未登记 family、失效的矩阵条目、缺少 layer/evidence 的条目都会失败。
`gapBudget` 是已知缺口的棘轮：实际缺口超过预算失败；低于预算会提示调低。
`--require-complete` 供发布门禁使用，要求 `explicit-gap` 为 0。
当前 1.20.1 矩阵：127 个 family，29 个 match、16 个 legacy、81 个 renderer、
1 个 no-geometry，0 个 explicit-gap；`--require-complete` 通过。该门禁只覆盖
基础几何和记录选择，不覆盖视觉验收、动画、shader 或方块实体。

`entity-version-audit` 读取矩阵中所有带 `layers` 的 `verified-match` /
`verified-legacy` 条目，对真实 1.20.1 jar 逐族比较。`.github/workflows/entity-audit.yml`
提供了 self-hosted 运行模板：runner 通过 `MINECRAFT_CLIENT_JAR` 和
`MINECRAFT_LIBRARIES` 提供本地 jar/库，仓库不提交任何 Minecraft 资产。

## 静态持物与瞬态边界

悦灵持物挂在 body 空间；恼鬼持物挂在对应 arm 空间，使用各自的缩放和位移，
再应用公共第三人称物品变换。静态帧固定 tick=0，包含模型零时刻的身体、手臂、
翅膀姿态及悦灵浮动偏移。变换依据本地 1.20.1 与 26.2 字节码核对，
其他版本的正式一致性仍需各自证据和用户审阅。

悦灵 holding/dancing 插值进度不是保存字段，固定为 0，不因拿着物品而猜成完整持物动画。
`VexFlags` 可作为显式渲染标志选择冲锋姿态与纹理，但不声称原版保存 NBT 含此字段，
也不从目标、速度或物品反推冲锋。缺失的瞬态上下文不能靠合成字段补成原始保存事实。

雪傀儡缺失 `Pumpkin` 时保留原版默认南瓜；只有显式 false 才视为被剪过。
四个本地 JAR 的保存字段读取／初始化字节码均已核查，但没有据此批准视觉表现。

普通 `Invisible` 会同时隐藏蘑菇牛的蘑菇和雪傀儡的南瓜，不把这些原生附加层误当作
仍可见的装备。蘑菇牛层的数值变换已核查四个本地 JAR 的字节码；这不等于批准其
全部模型或版本。`Glowing` 的原版描边还需要专用绘制通道与观察者／队伍上下文：
当前保留可绘制表面并报告 `ENTITY_MESH_MISSING_CONTEXT`，隐身时不以实色附加层冒充描边。

药箭的纹理状态仅在四个已取证数据版本（3465、4556、4671、4903）补齐：
旧版保存根字段 `Color` 优先于 `Potion`／`CustomPotionEffects`；现代版读取拾取物
`item.components.minecraft:potion_contents`，不借旧根字段或物品名称推测效果。
四个本地 renderer 均判断有符号颜色 `> 0`，不是 `!= -1`。现代推导色带不透明
ARGB alpha、为负数；自定义整数保持其原始有符号值。旧版空效果列表与非空但
全隐藏的效果列表也不同。这里只切换该版本原生 tipped atlas，不给整个箭体染色。
旧版 billboard／版本回退、1.21.11 的几何来源以及方向、俯仰、shake 仍未完成；
纹理选择的自动测试不构成完整实体支持或任何视觉批准。

## Model Authoring Checklist

每个模型和变体在标记 `reviewed: true` 前检查：

- [ ] 部件名、层级和 pivot 与原版一致。
- [ ] box 的 `from`/`to`、`inflate`、`mirror` 正确。
- [ ] UV 原点、贴图尺寸和贴图索引正确。
- [ ] 静态姿态、`Pose` 绑定、可见性和缩放正确。
- [ ] 变体谓词覆盖全部目标 NBT 字段。
- [ ] 贴图路径存在，且没有提交 Minecraft 资产。
- [ ] `sourceVersion` 记录模型来源版本。
- [ ] 用户逐个批准本项版本、状态和变体的最终视觉验收；抽样不批准未审阅项。

## Boundaries

- 不加载贴图、不生成网格、不做动画。
- 不静默回退未 reviewed 模型；发布门禁会失败。
- 不复制 Mojang 代码或资产；只记录几何事实和资源路径。

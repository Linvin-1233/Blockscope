---
title: "Litematic 格式"
description: "NBT 容器结构、方块索引打包、有符号区域坐标、实体原点、重叠语义与场景哈希。"
---

Litematic 文件按名称保存区域，每个区域具有独立的调色板、打包方块索引和实体记录。解析阶段校验容器，场景转换阶段归一化坐标并计算统计。区域统计分别累计存储的格子，网格生成则在输出面之前解析区域覆盖关系。

本文以含一块石头的区域 `A` 为例，计算坐标和打包索引，再加入重叠的空气区域，说明非空气存储计数与可见几何的区别。

## 容器解码与字段

`LitematicFile::parse_bytes` 按文件头识别 gzip（包括串接的多个成员）、zlib 或未压缩的 NBT。数值按大端序读取；字符串支持 Java 修改版 UTF-8 和标准 UTF-8 四字节序列。正常解码要求根标签后没有多余的解压数据。解压失败、NBT 损坏或超出解码预算时，解析器返回 `INVALID_NBT`。

根标签和每个区域都是 `Compound`。下表列出常用写法；标量整数字段也接受值在目标范围内的 `Byte`、`Short`、`Int` 或 `Long`。

| 位置 | 字段 | 类型与要求 |
| --- | --- | --- |
| 根 | `Version` | 必填 `Int`，支持 1–7。缺失或类型错误为 `INVALID_LITEMATIC`，版本超出范围为 `UNSUPPORTED_LITEMATIC_VERSION` |
| 根 | `SubVersion`、`MinecraftDataVersion` | 可选 `Int`。前者从 v7 引入；后者缺失时记为 `-1` |
| 根 | `Metadata`、`Regions` | 必填 `Compound`。前者可为空；后者按名称保存区域，至少一个。结构错误为 `INVALID_LITEMATIC` |
| 区域 | `Position`、`Size` | 必填 `Compound{x,y,z}` 或恰好含三个 `Int` 的 `List`。`Size` 可为负，不能为零 |
| 区域 | `DataVersion` | 可选 `Int`，优先于根标签的 `MinecraftDataVersion` |
| 区域 | `BlockStatePalette` | 非空 `List<Compound>`，每项描述一个方块状态 |
| 区域 | `BlockStates` | 必填 `LongArray`，按格子顺序紧密存放调色板索引 |
| 区域 | `TileEntities`、`Entities` | 可选 `List<Compound>`，分别保存方块实体和普通实体 |
| 区域 | `PendingBlockTicks`、`PendingFluidTicks` | 可选 `List<Compound>`，分别从 v3、v5 引入。只计数，不执行；非空时报告 `PENDING_TICKS_IGNORED` |

`parse_bytes` 成功仅表示容器有效。`LitematicFile::into_scene` 还会校验调色板、所有索引和实体，再计算边界、统计和诊断。`blockscope validate model.litematic` 执行这两个阶段。

## 区域坐标与格子顺序

设 `A` 的 `Position = [10,20,30]`，`Size = [-2,-3,-4]`。`Size` 包含起始格。每个轴的起点为 `p`、有符号尺寸为 `s`，另一端坐标为 `p + s - sign(s)`。归一化后，`origin` 取两端较小值，`size` 取 `abs(s)`。零尺寸、端点越界或区域体积溢出返回 `INVALID_REGION_BOUNDS`。

| 核对项 | 区域 A 的结果 |
| --- | --- |
| 最小角 `origin`、尺寸 `size` | `[9,18,27]`、`[2,3,4]`，共 24 格 |
| 上界 `origin + size` | `[11,21,31]`，不含这一端 |
| 场景坐标 `[10,20,29]` 减去 `origin` | 局部坐标 `[1,2,2]` |
| 从 0 开始的序号 `i = (y × sizeZ + z) × sizeX + x` | `(2 × 4 + 2) × 2 + 1 = 21` |

**负尺寸只改变起点到最小角的偏移，不反转索引。** 索引总是先沿 X 递增，再沿 Z，最后沿 Y。`Metadata.Origin` 不参与这次换算。

### 调色板校验与跨字索引

`BlockStatePalette` 每项必须有字符串 `Name`。缺少命名空间时补 `minecraft:`。名称为空、含空白、冒号两侧为空或出现多个冒号，都会触发 `UNSUPPORTED_PALETTE_FORMAT`。可选的 `Properties` 是值为字符串的复合标签；按键排序后得到如 `minecraft:oak_stairs[facing=east,half=top]` 的规范状态。调色板结构或属性类型错误为 `INVALID_PALETTE`。

设调色板总项数为 `N`，包括未引用的项。每格占 `b = max(2, ceil(log2(N)))` 位，`PackedIndices` 最多支持 32 位。体积为 `V` 时，需要 `ceil(V × b / 64)` 个 `long`。

| 调色板项数 | 1–4 | 5–8 | 9–16 | 17–32 | 33–64 | 65–128 |
| --- | --- | --- | --- | --- | --- | --- |
| 每格位数 | 2 | 3 | 4 | 5 | 6 | 7 |

将每个已解码的 `long` 视为 64 位无符号位串，从低位向高位读。第 `i` 格从第 `floor(i × b / 64)` 个字的第 `(i × b) mod 64` 位开始。若一个字放不下，剩余高位从下一个字的低位继续读，字间不留空隙。

区域 `A` 使用 6 项调色板，其中索引 0 为空气，索引 5 为石头。24 格共占 72 位，需要两个 `long`。第 21 格从第 63 位开始，索引 `5` 的二进制为 `101`：最低位 `1` 占第一个字的最高位，其余 `10` 占第二个字的最低两位。其他格均为空气时，NBT 有符号数值为 `[-9223372036854775808, 2]`。

- 数组为空、太短，或多出的整字含非零值：`BLOCK_STATE_DATA_LENGTH_MISMATCH`。
- 多出的整字全为零：截掉并报告 `BLOCK_STATE_PADDING_IGNORED`。这兼容把数组长度写成 `V × b` 个 `long` 的 SlopeCraft 5.x 文件。
- 索引不小于 `N`：`INVALID_PALETTE_INDEX`，错误中有区域名、局部坐标、序号和调色板索引。

## 方块实体与普通实体坐标

场景位置 `[10,20,29]` 对应方块实体的局部整数坐标 `[1,2,2]`，以及普通实体相对 `Position` 的 `Pos = [0,0,-1]`。普通实体按 `local_pos = Pos + Position - origin` 转换，负尺寸轴增加 `abs(Size) - 1`。该偏移不适用于方块实体。

| 规则 | `TileEntities` | `Entities` |
| --- | --- | --- |
| v1 载荷 | 包装项内的 `TileNBT` | 包装项内的 `EntityData` |
| v2 起 | 整个列表项 | 整个列表项 |
| 位置 | 整数 `x,y,z`，也接受三项整数列表 `Pos` | 三项数值列表 `Pos`，通常为 `Double`；允许落在区域外，如画和展示框 |
| 缺少 ID | `unknown`，报告 `MISSING_BLOCK_ENTITY_ID` | 补默认命名空间；缺失或非法时用 `minecraft:unknown`，报告 `MISSING_ENTITY_ID` |
| 同一区域内位置重复 | 后一项覆盖前一项，报告 `DUPLICATE_BLOCK_ENTITY`；结果按坐标排序 | 保留所有有效项和原顺序 |

两类记录的 `data` 都保留原始载荷。v1 优先从包装项取位置，从载荷取 `id`，缺失时再查另一处。非空列表的元素类型必须是 `Compound`；普通实体列表类型错误会使整个文件报 `INVALID_LITEMATIC`。

- 方块实体缺少有效位置时跳过该项，按区域汇总跳过的数量，报告 `MISSING_BLOCK_ENTITY_POSITION`。不读取 `components` 内的位置。位置超出 `[0, size)` 时丢弃该项，报告 `OUT_OF_BOUNDS_BLOCK_ENTITY`。v1 的 `TileNBT` 缺失或类型错误、方块实体列表结构错误仍会触发 `INVALID_BLOCK_ENTITY`。
- 普通实体缺少有效载荷或位置、坐标非有限或归一化后超过坐标上限：丢弃该项，报告 `INVALID_ENTITY`。`Rotation` 是以度为单位的 `[yaw,pitch]`，默认 `[0,0]`；`Motion` 是可选的三分量速度。两者格式错误时也报告 `INVALID_ENTITY`，但保留实体，分别采用默认朝向或不记录速度。

源码版的 `--no-entities` 隐藏普通实体及其附属物，`--no-block-entity-details` 隐藏依赖 NBT 的细节，如告示牌文字。`--ignore-block-entity-nbt` 则在解码时把 `TileEntities` 读成空列表。跳过的字段仍须满足长度和嵌套限制，内容必须完整。CLI `blockscope FILE` 会跳过不可见的容器物品和书页，保留可见物品和告示牌文字。其他命令仍使用完整解析器。

## 区域覆盖与清单统计

示例中的区域 `B` 在 `[10,20,29]` 包含一格空气，覆盖 `A` 中的石头。文件中的区域按名称字典序进入场景；查询方块时，最后一个覆盖该坐标的区域具有优先权，**空气也参与覆盖**。直接构造 `Scene` 的调用方通过传入的区域顺序决定优先级。

- `statistics.volume = 25`，`air = 24`，`nonAir = 1`。统计逐区域相加，`statistics.blocks` 按规范状态合并计数，包括空气。空气由 `minecraft:air`、`minecraft:cave_air`、`minecraft:void_air` 的名称判定，不看索引是否为 0。
- `bounds.volume = 24`。包围盒按 `[min, maxExclusive)` 计算，重叠不重复计入，分离区域之间的空隙也在盒内；体积超出 `u64` 时为 `null`。
- `REGION_OVERLAP` 按区域包围盒计算交叠体积，最多列出 64 对，余下只报数量。只有整个调色板都是空气的区域才报告 `EMPTY_REGION`。
- 如果没有实体等额外几何，`blockscope mesh model.litematic --json` 的 `quads` 为 0。移除 `B`，这块石头就有 6 个面。详见[网格几何](/zh/mesh-geometry)。

### 元数据校验

`Metadata` 内各字段均可省略，已知字段类型错误为 `INVALID_METADATA`。声明与实算结果不同会报告 `METADATA_MISMATCH`，不会改写场景。

| 字段 | 处理方式 |
| --- | --- |
| `RegionCount`、`TotalVolume`、`TotalBlocks` | 分别核对区域数、各区域体积之和、非空气格数；不核对负数声明 |
| `BlockEntityCount`、`BlockTickCount` | 非负时分别核对保留的方块实体数和待处理方块刻数，不含流体刻 |
| `EnclosingSize`、`Origin` | 写法同 `Position`。前者逐轴取绝对值后与场景尺寸比较；后者仅记录 |
| `Name`、`Author`、`Description`、`TimeCreated`、`TimeModified`、`McDataVersion`、`McVersion` | 保留声明值。`PreviewImageData` 为 `IntArray`，只记录长度 |

根标签的 `MinecraftDataVersion` 在 0–1630 时报告 `UNSUPPORTED_DATA_VERSION`。这些数据早于 1.13.2，解析器保留原名，不执行 Minecraft 的数据升级或重命名。

## 清单与哈希语义

`inspect --json` 输出 `schemaVersion: 1` 的清单。两个哈希均为小写十六进制 SHA-256，覆盖范围不同：

- `inputHash` 针对原始文件字节。重新压缩或修改作者名都可能改变它。
- `sceneHash` 按 `blockscope-scene-v1` 计算，包含 `Version`、根数据版本、场景边界，以及各区域的顺序、名称、归一化边界、数据版本、完整有序调色板、位宽、体积和保留的打包字。还包括两类实体的解析字段和原始载荷，以及两类待处理刻的数量。

仅修改作者、`SubVersion`、诊断或允许的零填充，不改变 `sceneHash`。重排调色板并同步重映射索引，即使图像相同，也可能改变该哈希。资源包、相机和绘制选项不在其覆盖范围内，因此 `sceneHash` 不能单独作为图像缓存键。

## 默认输入限制

| 作用范围 | `DecodeLimits` / `LitematicLimits` 默认值 |
| --- | --- |
| 原始输入 | 64 MiB |
| 解压后的数据、解码分配预算 | 各 512 MiB，分别检查。CLI `blockscope FILE` 和 `bench` 允许解压 16 GiB，分配预算仍为 512 MiB |
| NBT 深度、标签数 | 64、4,000,000 |
| 单个列表、单个数组 | 4,000,000 项、64,000,000 项 |
| 单个字符串 | 配置上限 1 MiB；文件中的 `u16` 长度最多表示 65,535 字节 |
| 区域数、坐标绝对值 | 1,024、30,000,000 |
| 单区域体积、各区域总体积 | 100,000,000 格、200,000,000 格 |
| 每区域的调色板、方块实体、普通实体、方块刻、流体刻 | 每个列表分别限 1,000,000 项 |

区域数量、体积或列表超限通常返回 `RESOURCE_LIMIT`，方块实体数量超限为 `BLOCK_ENTITY_LIMIT_EXCEEDED`。CLI 的 `--force-limits` 只提高部分预算，不解除坐标、嵌套深度或各类列表的限制。

## 验证与格式来源

- 压缩、截断和限额：`crates/nbt/tests/decode.rs`、`crates/litematic/tests/container.rs`。位打包往返见 `crates/scene/tests/properties.rs`。
- 实体、填充、统计和重叠：`crates/litematic/tests/region_data.rs`、`scene.rs`、`crates/mesh/tests/view.rs`。哈希和清单对照见 `crates/scene/tests/hash.rs`、`crates/cli/tests/golden.rs`。

格式依据 Litematica（LGPL-3.0）的 [文件读写](https://github.com/maruohon/litematica/blob/dc426db5b2ff93cc56790287d203d03944facf5d/src/main/java/fi/dy/masa/litematica/schematic/LitematicaSchematic.java)、[位数组](https://github.com/maruohon/litematica/blob/dc426db5b2ff93cc56790287d203d03944facf5d/src/main/java/fi/dy/masa/litematica/schematic/container/LitematicaBitArray.java)、[元数据](https://github.com/maruohon/litematica/blob/dc426db5b2ff93cc56790287d203d03944facf5d/src/main/java/fi/dy/masa/litematica/schematic/SchematicMetadata.java) 和[旧版紧密打包](https://github.com/maruohon/litematica/blob/27efd02b5f691a8999f1ac3854269f9fa202b5ca/src/main/java/litematica/schematic/container/TightLongBackedIntArray.java)实现，未复制其代码。`Standalone-Litematic-Renderer` 未提供许可证，仅用于观察行为，不作为代码或资产来源。

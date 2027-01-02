---
title: "资源包材质"
description: "资源优先级、模型与纹理解析、方块覆盖率、补充资源、字体支持及分配限制。"
---

材质准备将方块模型、实体与物品几何、纹理和字形解析为共享纹理集。方块覆盖率与已准备网格的纹理计数具有不同范围：**方块覆盖率不包含实体和告示牌文字**。

例如，仅含空气和掉落苹果栈的区域，在 `materials --json` 中的 `totalBlocks = 0`、`textured = 0`，但 PNG 仍可包含带纹理的苹果。

以下字段和解析规则以当前源码为准，资源参数示例见[材质与资源包](/zh/user/materials)。

## 报告字段与统计范围

比较 `materials` 和 `blockscope FILE` 时，输入、资源和内容开关必须一致。`materials` 至少需要一个资源来源，仅准备网格，不执行光栅化，因此 `renderReport.backendUsed` 为 `none`。

| `materials --json` 字段 | 统计对象与用途 |
| --- | --- |
| `entries[]` | 每种非空气方块状态一行。`state` 含属性，`count` 是出现次数，`kind` 是几何来源，`known` 表示是否识别该方块，`textured` 表示是否至少有一个面用上了贴图。 |
| 顶层 `totalBlocks`、`textured`、`missingTextures` | `totalBlocks = packModels + chests + fallback + unknown`。`textured` 累加 `textured = true` 各行的 `count`。`missingTextures` 统计解析这些方块时记录的缺失贴图路径，不按方块数累加。 |
| `renderMaterials` | `texturedQuads` 和 `untexturedQuads` 按准备好的网格面计数，包含启用的附加内容。`textures` 和 `textureBytes` 是合并后贴图集的条目数和字节数。`missingTextures` 和 `missingPaths` 统计这套贴图集记录的缺失路径。 |
| `renderReport.resources` | 按 `materials`、`entities`、`items`、`text` 分别报告资源准备诊断。`missingTexturePaths` 还可能包含被重叠区域覆盖的告示牌所引用的字体贴图，这些贴图仅参与检查。 |
| `renderReport.diagnostics[]` | `region`、`entityIndex`、`entityId` 和 `variantId` 定位记录，`code` 和 `message` 描述诊断。`renderReport.content` 标识启用的内容。 |

`textured / totalBlocks` 仅在分母非零时定义。某状态即使只有顶面包含纹理，该状态的全部方块仍计入 `textured`；纯色面则可能无需纹理。网格面数不表示相机最终可见面数。

## 方块模型与纹理解析

### 资源查找优先级

CLI 对每个路径依次查找 `--resource-pack`、`--client-jar`、`--assets`，跳过未提供的来源。覆盖包可以只替换 PNG，继续用基础资源中的模型。若覆盖包提供了同名 JSON，解析器读取整个文件，不合并两份 JSON；即使它语法有误，也不会再读基础层的同名文件。

目录可以从包根目录、`assets/` 或 `assets/minecraft/` 开始。jar 和 ZIP 直接按条目读取，支持 `assets/minecraft/…` 和 `minecraft/…`。方块状态和模型在 `assets/minecraft/` 下查找。贴图引用可以指定其他命名空间，例如 `demo:block/oak` 指向 `assets/demo/textures/block/oak.png`。这不代表能从 `assets/demo/blockstates/` 加载模组方块。

### 模型选择与面生成

1. 在 `blockstates/<名称>.json` 中，非空的 `variants` 优先。键只需匹配状态的一部分属性，匹配属性最多的键胜出，`""` 可匹配任意状态。否则，`multipart` 叠加所有满足 `when` 的部件和无条件部件，支持 `AND`、`OR` 和 `a|b`。变体和 `apply` 数组都只取第一项，不按权重抽样。
2. 在 `models/<路径>.json` 中沿 `parent` 继承。子模型按名称覆盖 `textures`；省略 `elements` 才继承，显式 `[]` 会清空父模型的元素。父链遇到循环或递归栈达到 64 层就停止展开，子模型自己的元素仍可能可用。
3. `from`、`to` 定义长方体。先应用元素的 `rotation` 和 `rescale`，再绕方块中心 `(8, 8, 8)` 依次应用状态的 X、Y 旋转。面可指定 `uv`、`rotation`、`cullface` 和 `tintindex`。元素旋转会清除 `cullface`。`uvlock` 处理整四分之一圈的旋转；`shade` 和 `ambientocclusion` 分别控制元素明暗和模型顶点环境光遮蔽。
4. 逐面解析 `texture`，可以是直接路径、`#side` 等变量或含 `sprite` 的对象。**变量没有定义或引用深度超过 32 时，该面不会生成，也没有 PNG 路径可报。** 如果路径已解析，但 PNG 缺失或无法解码，则保留这个面，改用纯色。`missingPaths` 中的 `block/oak_planks` 对应 `assets/minecraft/textures/block/oak_planks.png`。

资源包模型只有在选中单个变体、仅有一个未旋转的元素恰好覆盖 `0..16`、六个方向的面都已声明、状态旋转是 90° 的整数倍时，才可能标为完整立方体。这个标记描述几何，不保证每个像素都不透明。

### 几何回退规则

| `kind` | 几何来源与诊断范围 |
| --- | --- |
| `pack-model` | 至少生成了一个资源包模型面。部分面缺图不会触发整块替换。钟、附魔台和讲台还可追加内置部件。 |
| `chest` | 使用内置闭合箱体、盖和锁扣。`facing` 控制朝向，`type` 选择单箱或左右半箱，例如 `entity/chest/normal_left`。支持陷阱箱、铜箱和单体末影箱。缺图时保留形状；大箱接缝和锁扣位置为近似值。 |
| `fallback` | 使用内置几何，仍可能有贴图。旧版告示牌可用 `entity/signs/<木材>` 或 `entity/signs/hanging/<木材>`。普通回退先选模型的 `particle`，没有可解析的 `particle` 才按方块名和面选图，例如橡木楼梯用 `block/oak_planks`。选定的 PNG 缺失时用内置颜色。 |
| `unknown` | 没有匹配的资源包解析结果，内置样式也不认识该方块。没有可用贴图时显示品红色。 |

末地传送门和折跃门使用专用表面，不按普通方块模型选面。`renderReport.resources.materials` 中，`missingBlockstates` 记录找不到状态文件的情况，`missingModels` 包括没有匹配变体和找不到模型。它们不统计所有无效 JSON，也不等于顶层的 `fallback` 方块数。

## 补充几何与资源

场景准备阶段收集实体引用的方块状态、物品栈和字体。各模块生成只读快照后，按方块、实体、物品、文字的顺序合并纹理集。方块纹理 ID 保持不变，其他面增加所属纹理集的起始偏移。合并会对缺失路径去重，因此各模块缺失数不能直接相加。物品准备还读取候选分支，缺失纹理不一定参与当前视图。

### 实体与方块实体

实体使用所在区域非零的 `DataVersion`，否则使用场景的 `MinecraftDataVersion`。内置目录根据版本、实体 ID 和保存的 NBT 选择模型变体、纹理槽及路径别名。部件 UV 按模型声明的 `textureSize` 或分槽尺寸解释，高分辨率替换图必须保持原布局。

- 可选槽未选中时，跳过相应部件，不报缺图。已知实体的必需部件贴图缺失时，保留灰色面（`#9E9E9E`），检查 `ENTITY_MESH_MISSING_TEXTURE`。未知实体使用品红色回退模型，检查 `ENTITY_MESH_UNKNOWN_ENTITY`。
- 方块实体的静态外形和保存的细节分开处理。记录类型与所在方块不符时，检查 `ENTITY_MESH_BLOCK_ENTITY_MISMATCH`。`--no-entities` 关闭普通实体，不会关闭告示牌文字；`--no-block-entity-details` 才会关闭这些细节。如果请求了细节却用 `--ignore-block-entity-nbt` 跳过了原始数据，报告会出现 `BLOCK_ENTITY_NBT_IGNORED`。

### 物品栈与物品模型

物品栈支持旧式 `Count` / `tag` 和新式 `count` / `components`。**模型入口由数据版本决定，而非物品栈字段的大小写。**

| 数据版本 | `assets/minecraft/` 下的入口 |
| --- | --- |
| 小于 `4189` | `models/item/<id>.json`。`overrides` 中最后一个满足全部条件的模型生效。 |
| 从 `4189`（1.21.4）起 | `items/<id>.json`。优先使用 `minecraft:item_model` 组件，否则用物品 ID。支持 `model`、`composite`、`select`、`range_dispatch`、`condition`、`special` 和 `empty`。非 `minecraft` 的定义会计入 `unsupportedNamespaces`。 |

`builtin/generated` 用 `layer0` 到 `layer4` 的透明度轮廓生成薄片和侧面。图层指向缺失的 PNG 时可见灰色薄片；掉落物缺少模型则跳过物品，检查 `renderReport.resources.items.missingModels` 和 `ENTITY_MESH_MISSING_ITEM`。特殊物品还需要对应版本的几何实现，检查 `specialModelIssues` 和 `ENTITY_MESH_MISSING_SPECIAL`。例如，支持末地传送门方块不等于能绘制 `end_cube` 特殊物品。

### 告示牌与文字展示实体

告示牌文字来自保存的 NBT，与牌面模型独立。正反面分别读取 `front_text.messages`、`back_text.messages` 的前四行；旧版正面使用 `Text1` 到 `Text4`。普通告示牌每行允许 90 字体像素，悬挂式告示牌为 60。每条保存行仅显示折行后的第一段，因此行尾裁剪不一定表示字形缺失。

告示牌和 `text_display` 共用 `assets/minecraft/font/default.json`。默认字体无法加载时，没有可用的文字快照，检查 `ENTITY_MESH_MISSING_TEXT`。字体按声明顺序查找字形，支持 `reference`、`space`、`bitmap` 和 `unihex`；`ttf` 和 `legacy_unicode` 会被跳过，计入 `renderReport.resources.text.unsupportedProviders`。同时检查 `fontErrors` 和 `missingTextures`。

指定字体不可用时可回退到默认字体。选定字体缺少字形时，布局依次使用默认字体的 `?` 和半透明矩形。混淆文字固定使用 `?`。`resources.text` 描述字体准备，不累计逐行布局失败；`missingGlyphs` 为零不表示逐条诊断中没有缺字问题。

## 纹理采样、染色与透明度

- **帧和采样。** 只有 `.png.mcmeta` 含 `animation` 键时，才保留顶部 `min(宽, 高)` 行。没有该键时按整张图采样，不播放动画。普通面 UV 超出 `[0, 1)` 时重复。默认 `nearest` 取最近邻，`--texture-filter linear` 用双线性插值。没有多级渐远纹理，也不读取通用 PBR、法线或自发光贴图。
- **染色。** 普通方块面省略 `tintindex` 时不染色；提供时按方块种类染色。草色 `#91BD59` 和水色 `#3F76E4` 固定，不读生物群系色图。红石线用 `t = sqrt(power / 15)` 在 `#380000` 和 `#FF2020` 之间逐通道插值并四舍五入，强度范围为 0 到 15。内置色块也用这条曲线，便于区分低强度信号。
- **树叶。** 带染色索引的橡树、丛林树、金合欢树、深色橡树和红树的树叶以及藤蔓使用固定的平原叶色 `#77AB2F`。白桦树叶用 `#80A755`，云杉树叶用 `#619961`。樱花、杜鹃花、盛开的杜鹃花、苍白橡树和橙、红、黄三种杨树的树叶即使继承了 `tintindex`，也保留贴图原色。旧版树叶物品的索引 0 沿用同一规则。
- **透明度。** 普通方块先用内置样式的图层。若原层不透明、面未指定图层且贴图中有任一像素的 alpha 小于 255，该面改为镂空。CPU 光栅器将贴图与面颜色逐通道相乘，镂空面丢弃结果 alpha 小于 0.5 的像素。`force_translucent` 则让该面按半透明混合。

单个资源解压后上限为 8 MiB，PNG 每边最多 2048 像素。单个纹理集上限为 256 MiB，场景准备默认将所有模块合计限制为 256 MiB，包含生成纹理。PNG 按原始 `宽 × 高 × 4` 字节计算分配；16 × 32 动画条即使仅采样上半部分，也占 2048 字节。合并纹理集最多 65,535 项，`u16::MAX` 表示无纹理。`ASSET_LIMIT` 的诊断依据包括原始尺寸和总分配量；`--force-limits` 不提高纹理限制。

## 验证示例与输出约束

[掉落物集成测试](https://github.com/Linvin-1233/Blockscope/blob/main/crates/cli/tests/dropped_items.rs)使用合成资源构造空气与苹果场景。数据版本 `3953` 的物品栈使用 `components`，模型仍从 `models/item/apple.json` 读取。以下定向命令在仓库根目录执行：

```sh
cargo test -p blockscope-cli --test dropped_items materials_
```

该场景启用实体时，`renderMaterials.texturedQuads` 应大于零；使用 `--no-entities` 时应为零。移除测试包中的苹果模型后，`resources.items.missingModels` 应增加，而非缺失 PNG 计数增加。[告示牌集成测试](https://github.com/Linvin-1233/Blockscope/blob/main/crates/cli/tests/signs.rs)覆盖独立内容开关和字形像素。

逐字节比较 PNG 时，固定构建版本、输入、资源、相机和渲染参数，使用 `--backend cpu --precision exact`。不同 GPU 或驱动的输出可能不同。`mesh` 可以用资源包生成几何，但 OBJ 只写几何和法线，PLY 写几何和顶点 RGBA，两者都不导出 UV 或材质文件。

只提交合成测试资源。请勿提交客户端 jar、资源包、提取的贴图或字体、私有投影文件。使用资源时遵守 Minecraft EULA 和资源包许可。

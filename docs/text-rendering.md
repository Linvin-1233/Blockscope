# Text Rendering

`blockscope-text` 解析原版字体和文本组件，计算布局，并在文本局部坐标中生成
`TextQuad`。告示牌和 `text_display` 共用该模块；mesh 层负责世界坐标变换。

## API

```rust
let renderer = TextRenderer::open(source)?;
let snapshot = renderer.snapshot();

let component = TextComponent::from_json(r#"{"text":"Hello","color":"gold"}"#);
let layout = snapshot.layout(&component, &TextOptions::default());
let quads = layout.quads;
```

- `TextRenderer` 负责加载字体和贴图；`load_font_with_options` 可指定
  `uniform` / `jp` 字体过滤。
- `TextSnapshot` 不可变、`Send + Sync`、无 IO/无锁。
- `TextQuad.vertices` 是文本局部坐标：左上、右上、右下、左下，y 向下，单位字体像素；
  斜体只移动上边顶点。

## Font Providers

支持以下 provider：

- `reference`：展开并去重其他字体文件。
- `space`：只提供 advance。
- `bitmap`：PNG 网格、alpha 宽度扫描、`ascent`/`height`。
- `unihex`：ZIP 内 `.hex` 字形，16px 高，0.5 缩放，像素 run 输出。

`ttf` 和 `legacy_unicode` provider 不受支持；加载器跳过它们，并计入
`unsupportedProviders`。字体 `filter.uniform` / `filter.jp` 默认 false，
可通过 `FontOptions` 覆盖。

## Text Components

支持 `text`、`translate`/`fallback`/`with`、`extra`、`color`、`font`、
`bold`、`italic`、`underlined`、`strikethrough`、`obfuscated`。样式从父组件
继承，子组件覆盖。

旧版 `§` 码支持颜色、`l`/`o`/`n`/`m`/`k`/`r` 和 `§x` RGB。`score`、
`selector`、`keybind`、`nbt` 组件渲染为空并计入诊断。

## Layout

`TextOptions` 控制：

- `line_width`（默认 200）；
- `alignment`（left/center/right）；
- `shadow`；
- `opacity`；
- `font`（默认字体；组件里的显式 `font` 优先）；
- `background`；
- `see_through`。

行高为 9 字体像素。显式 `\n` 产生换行，自动换行在空格处断开；行尾空格不计入宽度。
阴影颜色为 RGB/4；粗体通过偏移副本绘制，斜体通过顶部顶点剪切实现。
下划线在 y=8、删除线在 y=3.5 生成 1px 矩形。背景覆盖文本 bounds，
向四周扩展 1 像素，并乘以 `opacity`。

## Missing Data

- 缺失字形回退到默认字体的 `?`，再回退到 1x1 半透明方块；回退方块使用
  `Translucent` 层。
- 缺失字体/贴图/provider、字体引用错误和 obfuscated 替换计入
  `TextDiagnostics`（`missingTextures`、`fontErrors` 等）。
- `obfuscated` 文本固定替换为 `?`，不使用随机字形。
- Unihex 用 1x1 白色贴图 + tint 输出像素 run，不生成大图集；`sizeOverrides`
  会裁剪并平移像素 run。

## Boundaries

- 不解析告示牌/`text_display` NBT；调用方负责版本字段解析及 `TextOptions` 配置。
- 不做世界坐标变换、billboard 或 transformation。
- `TextRenderer::open` 需要 `minecraft:default` 字体；缺少时返回
  `FONT_NOT_FOUND`，由调用方决定是否跳过文本渲染。
- 不提交 Minecraft 字体资产；真实 jar 测试需要 `MINECRAFT_CLIENT_JAR`。

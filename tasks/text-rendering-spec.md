# Spec: text-rendering

**状态:** 待评审  
**模块:** `text-rendering`  
**能力图:** `tasks/entity-rendering-capability-map.md`  
**依赖:** `material`, `mesh`  
**阻塞:** `entity-mesh`, `block-entity-details`

## Objective

提供一个共享的文本解析、布局和四边形生成层，供告示牌和 `text_display` 使用：

- 解析原版 `font/*.json` provider：`reference`、`space`、`bitmap`、`unihex`。
- 解析 JSON 文本组件、`translate`/`extra`、样式继承和旧版 `§` 格式码。
- 计算字形宽度、行宽、换行、对齐、阴影、粗体、斜体、下划线、删除线。
- 生成文本局部坐标的 `TextQuad`，由 `entity-mesh`/`block-entity-details` 变换到世界。
- 提供不可变、`Send + Sync`、无 IO 的 `TextSnapshot`。
- 对缺失字体/字形/不支持 provider 给出确定诊断和回退。

本模块不读取方块实体或实体 NBT，也不负责世界变换。

## Scope

### In scope

- 新 crate `blockscope-text`。
- 字体 provider 解析和引用去重。
- Bitmap、space、unihex 字形度量和四边形。
- 文本组件解析、样式继承、legacy 格式码。
- 文本布局、换行、对齐、背景矩形。
- 阴影、粗体、斜体、下划线、删除线。
- 缺失字形、缺字体、不支持 provider 的诊断。
- 合成字体/贴图和本地 client jar 测试。

### Out of scope

- 告示牌 `front_text`/`back_text` 的版本化 NBT 解析（`block-entity-details`）。
- `text_display` 实体的 transformation/billboard（`entity-mesh`）。
- TTF 字体栅格化；首版不支持，缺失字形回退。
- `legacy_unicode` provider（1.20 已移除）。
- 语言表、`score`/`selector`/`keybind`/`nbt` 动态组件求值。
- 容器/聊天 UI、文本输入和字体缩放 UI。

## Definitions

- **Font:** `assets/minecraft/font/<id>.json` 和它展开后的 provider 列表。
- **Provider:** 字体 JSON 中的 `space`、`bitmap`、`unihex`、`reference` 等。
- **Glyph:** 一个码点的度量、贴图/像素数据和样式偏移。
- **Styled run:** 应用继承后的文本片段：字符串 + 完整样式。
- **Text-local coordinates:** 原点在文本左上基线，x 向右，y 向下，单位字体像素。
- **TextQuad:** 文本局部的四边形，带 UV、tint、layer；斜体只移动上边顶点。

## Data Model

```rust
pub struct TextRenderer {
    source: AssetSource,
    fonts: HashMap<String, Arc<FontSet>>,
    textures: RefCell<TextureSet>,
    diagnostics: RefCell<TextDiagnostics>,
}

impl TextRenderer {
    pub fn open(source: AssetSource) -> Result<Self, TextError>;
    pub fn load_font(&mut self, id: &str) -> Result<(), TextError>;
    pub fn load_font_with_options(
        &mut self,
        id: &str,
        options: FontOptions,
    ) -> Result<(), TextError>;
    pub fn snapshot(&self) -> TextSnapshot;
    pub fn textures(&self) -> std::cell::Ref<'_, TextureSet>;
}

pub struct TextSnapshot {
    fonts: HashMap<String, Arc<FontSet>>,
    textures: TextureSet,
    diagnostics: TextDiagnostics,
}

impl TextSnapshot {
    pub fn layout(
        &self,
        component: &TextComponent,
        options: &TextOptions,
    ) -> TextLayout;
    pub fn textures(&self) -> &TextureSet;
    pub fn diagnostics(&self) -> &TextDiagnostics;
}

pub struct TextLayout {
    pub width: f32,
    pub height: f32,
    pub lines: Vec<TextLine>,
    pub quads: Vec<TextQuad>,
}

pub struct TextLine {
    pub x: f32,
    pub y: f32,
    pub width: f32,
}

pub struct TextQuad {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub uv: [[f32; 2]; 4],
    pub texture: u16,
    pub tint: Rgba,
    pub layer: RenderLayer,
}
```

`TextSnapshot` 必须 `Send + Sync`；`layout` 不进行 IO、不加锁。

## Text Components

```rust
pub enum TextContent {
    Literal(String),
    Translate { key: String, fallback: Option<String>, with: Vec<TextComponent> },
}

pub struct TextComponent {
    pub content: TextContent,
    pub style: TextStyle,
    pub extra: Vec<TextComponent>,
}

pub struct TextStyle {
    pub color: Rgba,
    pub font: String,
    pub bold: bool,
    pub italic: bool,
    pub underlined: bool,
    pub strikethrough: bool,
    pub obfuscated: bool,
}
```

- `TextComponent::from_json(&str)` 和 `from_value(&serde_json::Value)`。
- `TextComponent::from_nbt(&NbtValue)` 接受 String 或 Compound；字符串先尝试 JSON，失败则按 legacy 文本处理。
- 支持 `text`、`translate`（`fallback`、`with`）、`extra`、`color`、`font`、`bold`、`italic`、`underlined`、`strikethrough`、`obfuscated`。
- 样式继承：子组件覆盖父组件；`extra` 追加在父文本之后。
- `translate` 无 `fallback` 时使用 key；`with` 只做简单 `%s`/`%1$s` 替换。
- `score`/`selector`/`keybind`/`nbt` 渲染为空字符串并计入 `unsupported_components`。
- 旧版 `§` 码：`0-9a-f` 颜色、`l` 粗体、`o` 斜体、`n` 下划线、`m` 删除线、`k` obfuscated、`r` 重置。
- `obfuscated` 在静态渲染中使用确定的 `?` 替换并计入诊断；不引入随机性。

## Font Providers

`TextRenderer` 从 `assets/minecraft/font/default.json` 开始，递归展开 `reference`，按首次出现去重。

### Bitmap

```json
{
  "type": "bitmap",
  "file": "minecraft:font/ascii.png",
  "ascent": 7,
  "height": 8,
  "chars": ["...16 chars...", "..."]
}
```

- `file` 经 `TextureSet::load` 加载为字体贴图。
- 网格列数 = `chars` 最长行长度，行数 = `chars` 长度；单元格宽高 = 图像尺寸 / 网格。
- `height` 默认 8；缩放 = `height / cell_height`。
- 字形宽度扫描单元格内最后一个 alpha > 0 的像素列；`advance = actual_width * scale + 1`。
- `ascent` 决定基线上方高度；字形 top = baseline - ascent。
- `\u0000` 表示空槽。
- 缺失贴图：该 provider 的字形全部缺失，计入 `missing_textures`。

### Space

- `advances` 的每个字符映射到 advance；无贴图、无四边形。
- 负值按 0 处理。

### Unihex

- 读取 `hex_file` ZIP 根目录的 `.hex` 文件；每行 `<codepoint>:<data>`。
- 字形高度固定 16；宽度 = `data.len() * 4 / 16`，可为 8/16/24/32。
- 渲染缩放 0.5：advance = `width / 2 + 1`，阴影/粗体偏移 0.5。
- `size_overrides` 的 `left`/`right` 裁剪可见列；范围按 `from`/`to`。
- 像素四边形：每行连续的不透明像素合并为一个 1px 高的 run；使用 1x1 白色贴图 + tint。
- 需要给 `TextureSet` 增加 `insert_rgba(width, height, rgba) -> Option<u16>`，用于 1x1 白色纹理和未来生成图集。
- 26.2 Fabric jar 的 `include/unifont.json` 为空时，该 provider 不产生字形；这是合法数据。

### Unsupported providers

- `ttf`、`legacy_unicode` 和未知 `type`：跳过并计入 `unsupported_providers`；对应字形缺失。
- `filter.uniform` / `filter.jp`：默认都视为 false；可选的 `FontOptions` 允许强制 uniform/Japanese。
- `reference` 循环或缺失：保留已有 provider，记录 `font_errors`。

## Layout

```rust
pub struct TextOptions {
    pub line_width: f32,          // default 200
    pub alignment: TextAlignment, // left/center/right
    pub shadow: bool,
    pub opacity: f32,             // 0..1
    pub font: String,             // default minecraft:default
    pub background: Option<Rgba>,
    pub see_through: bool,
}

pub enum TextAlignment {
    Left,
    Center,
    Right,
}
```

- 行高 = 9 字体像素。
- 显式 `\n` 强制换行；自动换行在空格处优先，无法断行时按字形切分。
- 行宽计算使用 glyph advance；末尾空格不增加行宽。
- 对齐：left 从 0 开始；center/right 以 `line_width` 为基准。
- `shadow` 为每个字形和装饰线生成偏移副本，偏移 1（bitmap）或 0.5（unihex），颜色为 `RGB / 4`。
- `bold` 重复/扩展字形，偏移 1（bitmap）或 0.5（unihex）。
- `italic` 顶部相对底部右移 1/4 高度（或字体定义的 shear）。
- `underlined`/`strikethrough` 生成 1px 高的矩形，宽度等于文本 run 的 advance。
- `opacity` 乘以 tint alpha。
- `background` 非透明时生成覆盖文本 bounds 并向四周扩 1 像素的矩形，layer 为
  Translucent。
- `see_through` 使背景和文字使用 Translucent 层；否则文字使用 Cutout。

## Missing Glyphs and Diagnostics

```rust
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TextDiagnostics {
    pub fonts_loaded: u64,
    pub glyphs_rendered: u64,
    pub missing_glyphs: u64,
    pub missing_textures: u64,
    pub unsupported_providers: u64,
    pub unsupported_components: u64,
    pub obfuscated_replacements: u64,
    pub font_errors: u64,
}
```

- 缺失字形使用默认字体的 `?`；若 `?` 也缺失，使用 1x1 半透明方块，并使用
  `Translucent` 层。
- 缺失贴图不阻止布局；字形按缺失处理。
- 诊断是文本报告，不写入 Scene 诊断。

## Snapshot

- `TextRenderer` 加载字体和贴图；`snapshot()` 克隆 `TextureSet` 和已加载字体。
- 调用方必须在使用 `font` 字段前 `load_font`；`block-entity-details`/`entity-mesh` 扫描组件并预加载所需字体。
- 所有贴图和 unihex 数据在 snapshot 前完成，避免 GPU atlas identity 失效。
- `TextSnapshot` 无 IO、无锁、`Send + Sync`。

## Commands

```powershell
cargo build --workspace
cargo test -p blockscope-text
cargo test -p blockscope-material
cargo test -p blockscope-cli
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo xtask check
```

## Project Structure

```text
crates/text/Cargo.toml
crates/text/src/lib.rs
crates/text/src/component.rs
crates/text/src/font.rs
crates/text/src/bitmap.rs
crates/text/src/unihex.rs
crates/text/src/layout.rs
crates/text/src/style.rs
crates/text/src/snapshot.rs
crates/text/src/error.rs
crates/text/tests/*.rs
crates/material/src/texture.rs       insert_rgba delta
```

## Code Style

- Rust 2024，`rustfmt`，4 空格；类型 PascalCase，函数/变量 snake_case。
- provider 解析和字形度量集中在 `font.rs`/`bitmap.rs`/`unihex.rs`。
- 布局只产生 `TextQuad`，不接触世界坐标。
- 缺失数据是诊断，不 panic；未知组件/provider 确定回退。
- 文件保持在 800 行以内。

## Testing Strategy

- **Font JSON:** reference 去重、循环、缺失、filter、未知 provider。
- **Bitmap:** 网格尺寸、alpha 扫描、advance、ascent、HD 贴图缩放、空槽。
- **Space:** 正/负/零 advance。
- **Unihex:** 合成 ZIP、8/16/24/32 宽度、size override、0.5 缩放、像素 run。
- **Components:** text/extra/translate/style inheritance/legacy codes/unsupported types。
- **Layout:** 换行、空格、center/right、newline、背景尺寸。
- **Styles:** shadow、bold、italic、underline、strikethrough、opacity、obfuscated。
- **Snapshot:** 字体/贴图 ID 稳定、`Send + Sync`、多线程布局。
- **Real jar:** `MINECRAFT_CLIENT_JAR` 存在时加载 `font/default.json`，验证 ASCII、重音字符和 CJK 宽度；跳过 otherwise。

## Boundaries

- **Always:** 缺失字形有诊断；snapshot 不可变；不提交 Minecraft 资产；更新 `tasks/todo.md`。
- **Ask first:** 新增 workspace crate；修改 `TextureSet` API；支持 TTF 栅格化；改变行高/阴影约定。
- **Never:** 在世界坐标里生成文本；在 mesh 阶段加载字体贴图；静默丢弃整个文本；复制 Mojang 代码或资产。

## Success Criteria

- [x] `blockscope-text` 能加载 bitmap/space/unihex/reference 字体。
- [x] JSON 组件、样式继承和 legacy 格式码正确布局。
- [x] 换行、对齐、阴影、粗体、斜体、下划线、删除线和背景正确。
- [x] 缺失字形/provider 有确定诊断。
- [x] `TextSnapshot` 无 IO、无锁、`Send + Sync`。
- [x] 合成测试和本地 jar 测试通过。
- [x] `cargo xtask check` 通过。
- [x] 人工评审 spec 后才进入实现。

## Open Questions

1. Unihex 首版用“像素 run + 1x1 白纹理”，还是生成字体图集？本 spec 提议像素 run，避免大图集和批量上传。
2. TTF provider 首版不支持，只产生缺失字形；是否接受？原版 default 字体不使用 TTF。
3. Obfuscated 文本用固定 `?` 替换，牺牲动态随机性换取确定性；是否接受？
4. 文本背景矩形的精确 padding 和圆角/颜色处理在 `block-entity-details`/`entity-mesh` 中验证；本 spec 只定义覆盖文本 bounds。
5. 告示牌/文本显示的 NBT 版本差异由 `block-entity-details` 处理；本模块只接收 `TextComponent`。

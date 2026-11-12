use blockscope_mesh::Rgba;

pub const DEFAULT_FONT: &str = "minecraft:default";

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum TextAlignment {
    #[default]
    Left,
    Center,
    Right,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TextOptions {
    pub line_width: f32,
    pub alignment: TextAlignment,
    pub shadow: bool,
    pub opacity: f32,
    pub font: String,
    pub background: Option<Rgba>,
    pub see_through: bool,
}

impl Default for TextOptions {
    fn default() -> Self {
        Self {
            line_width: 200.0,
            alignment: TextAlignment::Left,
            shadow: false,
            opacity: 1.0,
            font: DEFAULT_FONT.to_string(),
            background: None,
            see_through: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct TextStyle {
    pub color: Rgba,
    pub font: String,
    pub bold: bool,
    pub italic: bool,
    pub underlined: bool,
    pub strikethrough: bool,
    pub obfuscated: bool,
}

impl Default for TextStyle {
    fn default() -> Self {
        Self {
            color: Rgba::WHITE,
            font: DEFAULT_FONT.to_string(),
            bold: false,
            italic: false,
            underlined: false,
            strikethrough: false,
            obfuscated: false,
        }
    }
}

pub const LEGACY_COLORS: [(&str, Rgba); 16] = [
    ("black", Rgba::rgb(0x00, 0x00, 0x00)),
    ("dark_blue", Rgba::rgb(0x00, 0x00, 0xAA)),
    ("dark_green", Rgba::rgb(0x00, 0xAA, 0x00)),
    ("dark_aqua", Rgba::rgb(0x00, 0xAA, 0xAA)),
    ("dark_red", Rgba::rgb(0xAA, 0x00, 0x00)),
    ("dark_purple", Rgba::rgb(0xAA, 0x00, 0xAA)),
    ("gold", Rgba::rgb(0xFF, 0xAA, 0x00)),
    ("gray", Rgba::rgb(0xAA, 0xAA, 0xAA)),
    ("dark_gray", Rgba::rgb(0x55, 0x55, 0x55)),
    ("blue", Rgba::rgb(0x55, 0x55, 0xFF)),
    ("green", Rgba::rgb(0x55, 0xFF, 0x55)),
    ("aqua", Rgba::rgb(0x55, 0xFF, 0xFF)),
    ("red", Rgba::rgb(0xFF, 0x55, 0x55)),
    ("light_purple", Rgba::rgb(0xFF, 0x55, 0xFF)),
    ("yellow", Rgba::rgb(0xFF, 0xFF, 0x55)),
    ("white", Rgba::rgb(0xFF, 0xFF, 0xFF)),
];

pub fn named_color(name: &str) -> Option<Rgba> {
    LEGACY_COLORS
        .iter()
        .find(|(color_name, _)| *color_name == name)
        .map(|(_, color)| *color)
}

pub fn parse_color(value: &str) -> Option<Rgba> {
    if value == "reset" {
        return Some(Rgba::WHITE);
    }
    if let Some(color) = named_color(value) {
        return Some(color);
    }
    Rgba::from_hex(value).ok()
}

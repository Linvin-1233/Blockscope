use serde::Serialize;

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

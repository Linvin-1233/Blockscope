use crate::component::TextComponent;
use crate::diagnostics::TextDiagnostics;
use crate::error::{TextError, TextErrorCode};
use crate::font::{FontOptions, FontSet, load_font};
use crate::layout::{TextLayout, TextQuad, layout};
use crate::style::{DEFAULT_FONT, TextOptions};
use blockscope_material::{AssetSource, TextureSet};
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;

pub struct TextRenderer {
    source: AssetSource,
    fonts: HashMap<String, Arc<FontSet>>,
    textures: RefCell<TextureSet>,
    white_texture: u16,
    missing_texture: u16,
    diagnostics: TextDiagnostics,
}

impl TextRenderer {
    pub fn open(source: AssetSource) -> Result<Self, TextError> {
        let mut textures = TextureSet::for_source(&source);
        let white_texture = textures
            .insert_generated_rgba(1, 1, || vec![255, 255, 255, 255])
            .ok_or_else(|| {
                TextError::new(
                    TextErrorCode::FontInvalid,
                    "cannot create white glyph texture",
                )
            })?;
        let missing_texture = textures
            .insert_generated_rgba(1, 1, || vec![255, 255, 255, 160])
            .ok_or_else(|| {
                TextError::new(
                    TextErrorCode::FontInvalid,
                    "cannot create missing glyph texture",
                )
            })?;
        let mut diagnostics = TextDiagnostics::default();
        let default = load_font(
            DEFAULT_FONT,
            FontOptions::default(),
            &source,
            &mut textures,
            &mut diagnostics,
        )?;
        let mut fonts = HashMap::new();
        fonts.insert(default.id.clone(), Arc::new(default));

        Ok(Self {
            source,
            fonts,
            textures: RefCell::new(textures),
            white_texture,
            missing_texture,
            diagnostics,
        })
    }

    pub fn load_font(&mut self, id: &str) -> Result<(), TextError> {
        self.load_font_with_options(id, FontOptions::default())
    }

    pub fn load_font_with_options(
        &mut self,
        id: &str,
        options: FontOptions,
    ) -> Result<(), TextError> {
        let id = crate::font::normalize_font_id(id);
        if self.fonts.contains_key(&id) {
            return Ok(());
        }
        let font = load_font(
            &id,
            options,
            &self.source,
            &mut self.textures.borrow_mut(),
            &mut self.diagnostics,
        )?;
        self.fonts.insert(id, Arc::new(font));
        Ok(())
    }

    pub fn snapshot(&self) -> TextSnapshot {
        TextSnapshot {
            fonts: self.fonts.clone(),
            textures: self.textures.borrow().clone(),
            white_texture: self.white_texture,
            missing_texture: self.missing_texture,
            diagnostics: self.diagnostics(),
        }
    }

    pub fn textures(&self) -> std::cell::Ref<'_, TextureSet> {
        self.textures.borrow()
    }

    pub fn diagnostics(&self) -> TextDiagnostics {
        let mut diagnostics = self.diagnostics.clone();
        diagnostics.missing_textures = diagnostics
            .missing_textures
            .saturating_add(self.textures.borrow().missing());
        diagnostics
    }
}

pub struct TextSnapshot {
    fonts: HashMap<String, Arc<FontSet>>,
    textures: TextureSet,
    white_texture: u16,
    missing_texture: u16,
    diagnostics: TextDiagnostics,
}

impl TextSnapshot {
    /// Check the exact lookup key used by styled runs after parsing.
    pub fn contains_font(&self, id: &str) -> bool {
        self.fonts.contains_key(id)
    }

    /// Whether a nonempty text run requested a font absent from this snapshot.
    pub fn uses_unavailable_font(&self, component: &TextComponent, options: &TextOptions) -> bool {
        crate::layout::uses_unavailable_font(&self.fonts, component, options)
    }

    pub fn layout(&self, component: &TextComponent, options: &TextOptions) -> TextLayout {
        self.collect_layout(component, options, None)
    }

    /// Layout only the first wrapped fragment, as used by each saved sign line.
    pub fn layout_first_line(
        &self,
        component: &TextComponent,
        options: &TextOptions,
    ) -> TextLayout {
        self.collect_layout(component, options, Some(1))
    }

    fn collect_layout(
        &self,
        component: &TextComponent,
        options: &TextOptions,
        line_limit: Option<usize>,
    ) -> TextLayout {
        layout(
            &self.fonts,
            self.white_texture,
            self.missing_texture,
            component,
            options,
            line_limit,
            |layout, quad| {
                layout.quads.push(quad);
                Ok::<_, std::convert::Infallible>(())
            },
        )
        .unwrap_or_else(|never| match never {})
    }

    /// Measure the wrapped lines, then emit quads in drawing order until the first error.
    /// The callback sees the final dimensions and lines; `layout.quads` stays empty.
    /// Use `Some(1)` for the first wrapped fragment of a saved sign row.
    pub fn try_for_each_quad<E>(
        &self,
        component: &TextComponent,
        options: &TextOptions,
        line_limit: Option<usize>,
        mut emit: impl FnMut(&TextLayout, TextQuad) -> Result<(), E>,
    ) -> Result<TextDiagnostics, E> {
        let layout = layout(
            &self.fonts,
            self.white_texture,
            self.missing_texture,
            component,
            options,
            line_limit,
            |layout, quad| emit(layout, quad),
        )?;
        Ok(layout.diagnostics)
    }

    pub fn textures(&self) -> &TextureSet {
        &self.textures
    }

    pub fn diagnostics(&self) -> &TextDiagnostics {
        &self.diagnostics
    }
}

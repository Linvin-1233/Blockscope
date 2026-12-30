use crate::MaterialError;
use crate::source::{AssetSource, TextureBudget, TextureReservation};
use std::collections::HashMap;
use std::io::Cursor;
use std::sync::Arc;

const MAX_TEXTURE_SIZE: u32 = 2048;
const MAX_TEXTURE_BYTES: u64 = 256 * 1024 * 1024;

mod entity_pass;
mod mipmap;
mod portal;
pub use entity_pass::EntityTexturePass;
pub use portal::PortalEffect;
use portal::PortalMetadata;
#[cfg(test)]
mod portal_tests;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextureFilter {
    Nearest,
    Linear,
}

#[derive(Debug, Clone)]
pub struct Texture {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl Texture {
    /// Sample one texel or a bilinear blend. UVs repeat outside `0..1`.
    #[inline]
    pub fn sample(&self, uv: [f32; 2], filter: TextureFilter) -> Option<[f32; 4]> {
        if self.width == 0 || self.height == 0 {
            return None;
        }

        // Nearest sampling dominates the CPU path, and almost all model UVs
        // stay inside 0..1. Skip the repeat/rem_euclid work in that common
        // case while keeping the exact rounding of the general path.
        if filter == TextureFilter::Nearest
            && (0.0..1.0).contains(&uv[0])
            && (0.0..1.0).contains(&uv[1])
        {
            let width = self.width as usize;
            let height = self.height as usize;
            let x = (uv[0] * self.width as f32) as usize;
            let y = (uv[1] * self.height as f32) as usize;
            let x = if x >= width { 0 } else { x };
            let y = if y >= height { 0 } else { y };
            let index = (y * width + x) * 4;
            const INV_255: f32 = 1.0 / 255.0;
            return Some([
                f32::from(self.rgba[index]) * INV_255,
                f32::from(self.rgba[index + 1]) * INV_255,
                f32::from(self.rgba[index + 2]) * INV_255,
                f32::from(self.rgba[index + 3]) * INV_255,
            ]);
        }

        let x = repeat(uv[0]) * self.width as f32;
        let y = repeat(uv[1]) * self.height as f32;
        Some(match filter {
            TextureFilter::Nearest => texel(self, x.floor() as i32, y.floor() as i32),
            TextureFilter::Linear => bilinear(self, x - 0.5, y - 0.5),
        })
    }
}

type Tile16 = [[f32; 4]; 256];

#[derive(Debug)]
pub struct TextureSet {
    mipmaps: Vec<std::sync::OnceLock<mipmap::Levels>>,
    nearest: std::sync::OnceLock<Vec<Option<Box<Tile16>>>>,
    /// Shared so cloning a set for a material snapshot only bumps refcounts.
    textures: Vec<Arc<Texture>>,
    /// Per-texture alpha flag, computed once when the texture is decoded.
    transparency: Vec<bool>,
    effects: Vec<Option<PortalMetadata>>,
    effect_count: usize,
    entity_passes: HashMap<u16, entity_pass::Metadata>,
    lookup: HashMap<String, Option<u16>>,
    bytes: u64,
    mipmap_budget: std::sync::Mutex<mipmap::Budget>,
    byte_limit: u64,
    missing: u64,
    missing_paths: Vec<String>,
    /// Identity token for process-wide GPU resource caches. A clone gets a new
    /// token because it can be mutated independently of the source set.
    identity: Arc<()>,
    budget: TextureBudget,
}

impl Default for TextureSet {
    fn default() -> Self {
        Self::new()
    }
}

impl Clone for TextureSet {
    fn clone(&self) -> Self {
        Self {
            textures: self.textures.clone(),
            mipmaps: (0..self.len()).map(|_| Default::default()).collect(),
            nearest: Default::default(),
            transparency: self.transparency.clone(),
            effects: self.effects.clone(),
            effect_count: self.effect_count,
            entity_passes: self.entity_passes.clone(),
            lookup: self.lookup.clone(),
            bytes: self.bytes,
            mipmap_budget: Default::default(),
            byte_limit: self.byte_limit,
            missing: self.missing,
            missing_paths: self.missing_paths.clone(),
            identity: Arc::new(()),
            budget: self.budget.clone(),
        }
    }
}

impl TextureSet {
    pub fn new() -> Self {
        Self::with_budget(TextureBudget::default())
    }

    fn with_budget(budget: TextureBudget) -> Self {
        Self {
            textures: Vec::new(),
            mipmaps: Vec::new(),
            nearest: Default::default(),
            transparency: Vec::new(),
            effects: Vec::new(),
            effect_count: 0,
            entity_passes: HashMap::new(),
            lookup: HashMap::new(),
            bytes: 0,
            mipmap_budget: Default::default(),
            byte_limit: MAX_TEXTURE_BYTES,
            missing: 0,
            missing_paths: Vec::new(),
            identity: Arc::new(()),
            budget,
        }
    }

    /// Bind generated textures to the source group's current and future
    /// request scopes, including allocations made before the first load.
    pub fn for_source(source: &AssetSource) -> Self {
        Self::with_budget(source.texture_budget())
    }

    /// Weak identity used to key process-wide GPU caches without keeping the
    /// texture set alive.
    pub fn identity(&self) -> std::sync::Weak<()> {
        Arc::downgrade(&self.identity)
    }

    pub fn len(&self) -> usize {
        self.textures.len()
    }

    pub fn is_empty(&self) -> bool {
        self.textures.is_empty()
    }

    pub fn missing(&self) -> u64 {
        self.missing
    }

    pub fn missing_paths(&self) -> &[String] {
        &self.missing_paths
    }

    /// Decoded texture bytes currently held by this set.
    pub fn bytes(&self) -> u64 {
        self.bytes
            + self
                .mipmap_budget
                .lock()
                .expect("mipmap budget poisoned")
                .bytes
    }

    /// Keep the preparation limit in force for levels generated during drawing.
    pub fn limit_bytes(&mut self, limit: u64) -> Result<(), MaterialError> {
        if self.bytes() > limit {
            return Err(MaterialError::limit(
                "decoded texture set exceeds byte limit",
            ));
        }
        self.byte_limit = self.byte_limit.min(limit);
        Ok(())
    }

    /// Load a texture path such as `block/stone` or `minecraft:block/stone`.
    /// Returns `None` when the asset is missing or cannot be decoded.
    pub fn load(&mut self, source: &AssetSource, path: &str) -> Option<u16> {
        self.load_with_alternatives(source, path, [])
    }

    /// Load either spelling of a versioned atlas path. Both paths use the same
    /// namespace validation as `load`; only a genuine miss tries the alternate
    /// after a scoped allocation/read failure has been ruled out. Missing
    /// diagnostics are recorded once, only when neither spelling loads.
    pub fn load_either(
        &mut self,
        source: &AssetSource,
        path: &str,
        alternative: &str,
    ) -> Option<u16> {
        self.load_with_alternatives(source, path, [alternative])
    }

    pub(crate) fn load_with_alternatives<'a>(
        &mut self,
        source: &AssetSource,
        path: &str,
        alternatives: impl IntoIterator<Item = &'a str>,
    ) -> Option<u16> {
        self.budget = source.texture_budget();
        self.budget.check().ok()?;
        let path = normalize_texture_path(path)?;
        if let Some(cached) = self.lookup.get(&path) {
            return *cached;
        }
        let id = self.load_uncached(source, &path);
        self.budget.check().ok()?;
        if id.is_none() {
            for alternative in alternatives {
                let alternative = normalize_texture_path(alternative)?;
                if let Some(cached) = self.lookup.get(&alternative) {
                    if cached.is_some() {
                        return *cached;
                    }
                    continue;
                }
                let alternate = self.load_uncached(source, &alternative);
                self.budget.check().ok()?;
                if alternate.is_some() {
                    // Several virtual sheets can share one historical name.
                    self.lookup.insert(alternative, alternate);
                    return alternate;
                }
            }
            self.missing += 1;
            self.missing_paths.push(path.clone());
        }
        self.lookup.insert(path, id);
        id
    }

    fn load_uncached(&mut self, source: &AssetSource, path: &str) -> Option<u16> {
        self.check_set_capacity(0)?;
        let (namespace, path) = path.split_once(':').unwrap_or(("minecraft", path));
        let asset = format!("assets/{namespace}/textures/{path}.png");
        let read = |asset: &str| match source.read(asset) {
            Ok(bytes) => bytes,
            Err(error) => {
                self.budget.record_error(error);
                None
            }
        };
        let bytes = read(&asset)?;
        let animated = read(&format!("{asset}.mcmeta")).is_some_and(|bytes| has_animation(&bytes));
        self.budget.check().ok()?;

        let (width, height, rgba, reservation) = decode_png(
            &bytes,
            animated,
            &self.budget,
            self.byte_limit - self.bytes(),
        )?;
        let id = self.store_rgba(width, height, rgba)?;
        reservation.commit();
        Some(id)
    }

    /// Insert a decoded RGBA texture. Used for generated glyph textures.
    pub fn insert_rgba(&mut self, width: u32, height: u32, rgba: Vec<u8>) -> Option<u16> {
        if width == 0 || height == 0 {
            return None;
        }
        if width > MAX_TEXTURE_SIZE || height > MAX_TEXTURE_SIZE {
            self.budget.record_error(MaterialError::limit(
                "generated texture dimensions exceed limit",
            ));
            return None;
        }
        let expected = usize::try_from(width)
            .ok()?
            .checked_mul(usize::try_from(height).ok()?)?
            .checked_mul(4)?;
        if rgba.len() != expected {
            return None;
        }
        let size = rgba.capacity() as u64;
        self.check_set_capacity(size)?;
        let reservation = self.budget.reserve(size).ok()?;
        let id = self.store_rgba(width, height, rgba)?;
        reservation.commit();
        Some(id)
    }

    /// Reserve dimensions before invoking an in-tree texture generator.
    pub fn insert_generated_rgba(
        &mut self,
        width: u32,
        height: u32,
        generate: impl FnOnce() -> Vec<u8>,
    ) -> Option<u16> {
        if width == 0 || height == 0 {
            return None;
        }
        if width > MAX_TEXTURE_SIZE || height > MAX_TEXTURE_SIZE {
            self.budget.record_error(MaterialError::limit(
                "generated texture dimensions exceed limit",
            ));
            return None;
        }
        let size = u64::from(width) * u64::from(height) * 4;
        self.check_set_capacity(size)?;
        u16::try_from(self.textures.len()).ok()?;
        let reservation = self.budget.reserve(size).ok()?;
        let rgba = generate();
        // insert_rgba charges actual Vec capacity; the preflight reservation
        // protected the allocation itself and is replaced without copying.
        drop(reservation);
        self.insert_rgba(width, height, rgba)
    }

    fn check_set_capacity(&self, size: u64) -> Option<()> {
        self.budget.check().ok()?;
        if u16::try_from(self.textures.len()).is_err() {
            self.budget
                .record_error(MaterialError::limit("texture count exceeds limit"));
            return None;
        }
        if self.bytes().checked_add(size)? > self.byte_limit {
            self.budget.record_error(MaterialError::limit(
                "decoded texture set exceeds byte limit",
            ));
            return None;
        }
        Some(())
    }

    fn store_rgba(&mut self, width: u32, height: u32, rgba: Vec<u8>) -> Option<u16> {
        let size = rgba.capacity() as u64;
        let has_alpha = rgba.as_chunks::<4>().0.iter().any(|pixel| pixel[3] < 255);
        let id = u16::try_from(self.textures.len()).ok()?;
        self.mipmaps.push(Default::default());
        self.textures.push(Arc::new(Texture {
            width,
            height,
            rgba,
        }));
        self.transparency.push(has_alpha);
        self.effects.push(None);
        self.bytes += size;
        self.identity = Arc::new(());
        Some(id)
    }

    pub fn get(&self, id: u16) -> Option<&Texture> {
        self.textures.get(usize::from(id)).map(Arc::as_ref)
    }

    /// CPU nearest-neighbour acceleration for 16×16 textures. IDs are append-only.
    /// Textures added after first use still sample through the regular byte path.
    #[inline]
    pub fn nearest16(&self, id: u16) -> Option<&Tile16> {
        if cfg!(target_arch = "wasm32") {
            return None;
        }
        self.nearest
            .get_or_init(|| {
                // Bound the optional expanded pixels to 4 MiB even for large packs.
                self.textures
                    .iter()
                    .take(1024)
                    .map(|texture| {
                        if texture.width != 16 || texture.height != 16 {
                            return None;
                        }
                        let bytes: &[[u8; 4]; 256] =
                            texture.rgba.as_chunks::<4>().0.try_into().ok()?;
                        Some(Box::new(
                            bytes.map(|rgba| rgba.map(|c| f32::from(c) * (1. / 255.))),
                        ))
                    })
                    .collect()
            })
            .get(id as usize)?
            .as_deref()
    }

    pub fn has_transparency(&self, id: u16) -> bool {
        self.transparency
            .get(usize::from(id))
            .copied()
            .unwrap_or(false)
    }

    #[inline]
    pub fn sample(&self, id: u16, uv: [f32; 2], filter: TextureFilter) -> Option<[f32; 4]> {
        if self.effects.get(usize::from(id))?.is_some() {
            return None;
        }
        self.get(id)?.sample(uv, filter)
    }

    /// Share one prepared texture without copying its pixels or duplicating an existing Arc.
    pub fn append_texture(&mut self, source: &TextureSet, id: u16) -> Option<u16> {
        self.budget.check().ok()?;
        if let Some(effect) = source.entity_passes.get(&id) {
            let effect = effect.remap(|id| self.append_texture(source, id))?;
            return self.insert_entity_metadata(effect);
        }
        if let Some(effect) = source.effects.get(usize::from(id)).copied().flatten() {
            let sky = self.append_texture(source, effect.sky)?;
            let portal = self.append_texture(source, effect.portal)?;
            return self.insert_portal_effect(sky, portal, effect.layers == 16);
        }
        let texture = source.textures.get(usize::from(id))?;
        if let Some(existing) = self.textures.iter().enumerate().position(|(index, old)| {
            Arc::ptr_eq(old, texture)
                && self.effects[index].is_none()
                && !self.entity_passes.contains_key(&(index as u16))
        }) {
            return u16::try_from(existing).ok();
        }
        let size = texture.rgba.capacity() as u64;
        self.check_set_capacity(size)?;
        let new_id = u16::try_from(self.textures.len()).ok()?;
        self.mipmaps.push(Default::default());
        self.textures.push(Arc::clone(texture));
        self.transparency.push(source.has_transparency(id));
        self.effects.push(None);
        self.bytes += size;
        self.identity = Arc::new(());
        Some(new_id)
    }

    /// Append every texture in `other` and return the ID offset. Texture ids in
    /// `other` are valid in the merged set after adding `offset`. Existing
    /// lookup paths keep their original ids.
    pub fn append(&mut self, other: &TextureSet) -> Option<u16> {
        self.budget.check().ok()?;
        let offset = u16::try_from(self.textures.len()).ok()?;
        let total = self.textures.len().checked_add(other.textures.len())?;
        if total > usize::from(u16::MAX) {
            self.budget
                .record_error(MaterialError::limit("texture count exceeds limit"));
            return None;
        }
        self.check_set_capacity(other.bytes)?;

        self.textures.extend(other.textures.iter().cloned());
        self.mipmaps.resize_with(total, Default::default);
        self.transparency.extend_from_slice(&other.transparency);
        self.effects.extend(other.effects.iter().map(|effect| {
            effect.map(|effect| PortalMetadata {
                sky: effect.sky + offset,
                portal: effect.portal + offset,
                layers: effect.layers,
            })
        }));
        self.effect_count += other.effect_count;
        self.entity_passes
            .extend(other.entity_passes.iter().map(|(&id, effect)| {
                (
                    id + offset,
                    effect
                        .remap(|id| Some(id + offset))
                        .expect("validated texture IDs"),
                )
            }));
        self.bytes = self.bytes.saturating_add(other.bytes);

        for (path, id) in &other.lookup {
            self.lookup
                .entry(path.clone())
                .or_insert_with(|| id.map(|id| offset + id));
        }
        for path in &other.missing_paths {
            if !self.missing_paths.contains(path) {
                self.missing_paths.push(path.clone());
            }
        }
        self.missing = self.missing_paths.len() as u64;
        self.identity = Arc::new(());
        Some(offset)
    }
}

fn normalize_texture_path(path: &str) -> Option<String> {
    let (namespace, path) = path.split_once(':').unwrap_or(("minecraft", path));
    let path = path.strip_prefix("textures/").unwrap_or(path);
    if namespace.is_empty()
        || matches!(namespace, "." | "..")
        || !namespace
            .bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || b"_.-".contains(&c))
        || path.is_empty()
        || !path
            .bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || b"/_.-".contains(&c))
        || path.split('/').any(|part| matches!(part, "" | "." | ".."))
    {
        return None;
    }
    Some(if namespace == "minecraft" {
        path.to_string()
    } else {
        format!("{namespace}:{path}")
    })
}

#[inline]
fn repeat(value: f32) -> f32 {
    if (0.0..1.0).contains(&value) {
        value
    } else {
        value.rem_euclid(1.0)
    }
}

#[inline]
fn texel(texture: &Texture, x: i32, y: i32) -> [f32; 4] {
    let width = texture.width as i32;
    let height = texture.height as i32;
    let x = x.rem_euclid(width) as usize;
    let y = y.rem_euclid(height) as usize;
    let index = (y * texture.width as usize + x) * 4;
    const INV_255: f32 = 1.0 / 255.0;
    [
        f32::from(texture.rgba[index]) * INV_255,
        f32::from(texture.rgba[index + 1]) * INV_255,
        f32::from(texture.rgba[index + 2]) * INV_255,
        f32::from(texture.rgba[index + 3]) * INV_255,
    ]
}

#[inline]
fn bilinear(texture: &Texture, x: f32, y: f32) -> [f32; 4] {
    let x0 = x.floor();
    let y0 = y.floor();
    let tx = x - x0;
    let ty = y - y0;
    let x0 = x0 as i32;
    let y0 = y0 as i32;

    let c00 = texel(texture, x0, y0);
    let c10 = texel(texture, x0 + 1, y0);
    let c01 = texel(texture, x0, y0 + 1);
    let c11 = texel(texture, x0 + 1, y0 + 1);

    let mut out = [0.0f32; 4];
    for channel in 0..4 {
        let top = c00[channel] + (c10[channel] - c00[channel]) * tx;
        let bottom = c01[channel] + (c11[channel] - c01[channel]) * tx;
        out[channel] = top + (bottom - top) * ty;
    }
    out
}

fn decode_png(
    bytes: &[u8],
    animated: bool,
    budget: &TextureBudget,
    remaining: u64,
) -> Option<(u32, u32, Vec<u8>, TextureReservation)> {
    // IHDR is fixed-position. Check it before asking the PNG reader to allocate
    // decoded buffers, including when a hostile stream contains no pixel data.
    if bytes.get(..8)? != b"\x89PNG\r\n\x1a\n"
        || bytes.get(8..12)? != 13u32.to_be_bytes()
        || bytes.get(12..16)? != b"IHDR"
    {
        return None;
    }
    let width = u32::from_be_bytes(bytes.get(16..20)?.try_into().ok()?);
    let source_height = u32::from_be_bytes(bytes.get(20..24)?.try_into().ok()?);
    if width == 0 || source_height == 0 {
        return None;
    }
    if width > MAX_TEXTURE_SIZE || source_height > MAX_TEXTURE_SIZE {
        budget.record_error(MaterialError::limit(
            "decoded texture dimensions exceed limit",
        ));
        return None;
    }
    let rgba_size = u64::from(width) * u64::from(source_height) * 4;
    if rgba_size > remaining {
        budget.record_error(MaterialError::limit(
            "decoded texture set exceeds byte limit",
        ));
        return None;
    }
    let reservation = budget.reserve(rgba_size).ok()?;
    let mut decoder = png::Decoder::new(Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().ok()?;
    let output_size = reader.output_buffer_size()?;
    let allocation = usize::try_from(rgba_size).ok()?;
    if output_size > allocation {
        return None;
    }
    // Decode into the final allocation. Expand RGB/grayscale backwards in
    // place rather than retaining a second decoded pixel buffer.
    let mut rgba = vec![0u8; allocation];
    let info = reader.next_frame(&mut rgba).ok()?;
    expand_to_rgba(
        &mut rgba,
        width as usize * source_height as usize,
        info.color_type,
    )?;
    let frame_height = if animated {
        width.min(source_height)
    } else {
        source_height
    };
    // Truncation keeps the original allocation; bytes() accounts for capacity.
    rgba.truncate(width as usize * frame_height as usize * 4);
    Some((width, frame_height, rgba, reservation))
}

fn expand_to_rgba(rgba: &mut [u8], pixels: usize, color: png::ColorType) -> Option<()> {
    if color == png::ColorType::Rgba {
        return Some(());
    }
    for pixel in (0..pixels).rev() {
        let value = match color {
            png::ColorType::Rgb => {
                let index = pixel * 3;
                [rgba[index], rgba[index + 1], rgba[index + 2], 255]
            }
            png::ColorType::GrayscaleAlpha => {
                let index = pixel * 2;
                [rgba[index], rgba[index], rgba[index], rgba[index + 1]]
            }
            png::ColorType::Grayscale => [rgba[pixel], rgba[pixel], rgba[pixel], 255],
            png::ColorType::Indexed => return None,
            png::ColorType::Rgba => unreachable!(),
        };
        rgba[pixel * 4..pixel * 4 + 4].copy_from_slice(&value);
    }
    Some(())
}

fn has_animation(bytes: &[u8]) -> bool {
    serde_json::from_slice::<serde_json::Value>(bytes)
        .ok()
        .and_then(|json| json.get("animation").cloned())
        .is_some()
}

#[cfg(test)]
mod tests;

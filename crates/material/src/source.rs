use crate::{MaterialError, MaterialErrorCode};
use std::cell::RefCell;
use std::fs::{self, File};
use std::io::{Cursor, Read, Seek};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use zip::ZipArchive;

const MAX_ASSET_BYTES: usize = 8 * 1024 * 1024;

type InMemoryArchive = RefCell<ZipArchive<Cursor<Arc<[u8]>>>>;

/// Shared by a source group, not by the runtime. Inactive groups retain no
/// request policy, so long-lived asset caches can serve later requests.
#[derive(Clone, Debug, Default)]
pub(crate) struct TextureBudget(Arc<Mutex<Option<Arc<Mutex<TextureBudgetRequest>>>>>);

#[derive(Debug)]
struct TextureBudgetRequest {
    max: u64,
    used: u64,
    scopes: usize,
    error: Option<MaterialError>,
}

/// A request's decoded-texture allocation limit, shared by every source fork.
/// Nested scopes retain the outer scope's cap and sticky error.
pub struct TextureBudgetScope {
    group: TextureBudget,
    request: Arc<Mutex<TextureBudgetRequest>>,
    outermost: bool,
}

impl TextureBudgetScope {
    /// Whether this scope started the request (rather than joining one).
    pub const fn is_outermost(&self) -> bool {
        self.outermost
    }

    /// Conservatively account for decoded caches that predate this request.
    /// Call once at the outermost preparation entry.
    pub fn reserve_existing(&self, bytes: u64) -> Result<(), MaterialError> {
        reserve_request(&self.request, bytes)?.commit();
        Ok(())
    }

    /// Surface errors from texture APIs whose existing interface returns Option.
    pub fn check(&self) -> Result<(), MaterialError> {
        self.request
            .lock()
            .expect("texture budget poisoned")
            .error
            .clone()
            .map_or(Ok(()), Err)
    }
}

impl Drop for TextureBudgetScope {
    fn drop(&mut self) {
        let mut group = self.group.0.lock().expect("texture budget poisoned");
        let mut request = self.request.lock().expect("texture budget poisoned");
        request.scopes -= 1;
        if request.scopes == 0 {
            *group = None;
        }
    }
}

/// A temporary reservation rolls back on decode/insertion failure. Committing
/// keeps actual texture allocations charged for the rest of the request.
pub(crate) struct TextureReservation {
    request: Option<Arc<Mutex<TextureBudgetRequest>>>,
    bytes: u64,
}

impl TextureReservation {
    pub(crate) fn commit(mut self) {
        self.bytes = 0;
    }
}

impl Drop for TextureReservation {
    fn drop(&mut self) {
        if let Some(request) = &self.request {
            request.lock().expect("texture budget poisoned").used -= self.bytes;
        }
    }
}

fn reserve_request(
    request: &Arc<Mutex<TextureBudgetRequest>>,
    bytes: u64,
) -> Result<TextureReservation, MaterialError> {
    let mut budget = request.lock().expect("texture budget poisoned");
    if let Some(error) = &budget.error {
        return Err(error.clone());
    }
    let Some(used) = budget
        .used
        .checked_add(bytes)
        .filter(|used| *used <= budget.max)
    else {
        let error = MaterialError::limit(format!(
            "decoded texture allocations exceed {} byte request limit",
            budget.max
        ));
        budget.error = Some(error.clone());
        return Err(error);
    };
    budget.used = used;
    Ok(TextureReservation {
        request: Some(Arc::clone(request)),
        bytes,
    })
}

impl TextureBudget {
    fn scope(&self, max: u64) -> TextureBudgetScope {
        let mut group = self.0.lock().expect("texture budget poisoned");
        let outermost = group.is_none();
        let request = group.get_or_insert_with(|| {
            Arc::new(Mutex::new(TextureBudgetRequest {
                max,
                used: 0,
                scopes: 0,
                error: None,
            }))
        });
        request.lock().expect("texture budget poisoned").scopes += 1;
        TextureBudgetScope {
            group: self.clone(),
            request: Arc::clone(request),
            outermost,
        }
    }

    pub(crate) fn reserve(&self, bytes: u64) -> Result<TextureReservation, MaterialError> {
        let request = self.0.lock().expect("texture budget poisoned").clone();
        match request {
            Some(request) => reserve_request(&request, bytes),
            None => Ok(TextureReservation {
                request: None,
                bytes: 0,
            }),
        }
    }

    pub(crate) fn check(&self) -> Result<(), MaterialError> {
        let request = self.0.lock().expect("texture budget poisoned").clone();
        match request {
            Some(request) => request
                .lock()
                .expect("texture budget poisoned")
                .error
                .clone()
                .map_or(Ok(()), Err),
            None => Ok(()),
        }
    }

    pub(crate) fn record_error(&self, error: MaterialError) {
        if let Some(request) = self.0.lock().expect("texture budget poisoned").as_ref() {
            request
                .lock()
                .expect("texture budget poisoned")
                .error
                .get_or_insert(error);
        }
    }
}

/// Ordered asset lookup: overlay layers first, then the base source.
pub struct AssetSource {
    layers: Vec<Layer>,
    recipes: Vec<Recipe>,
    texture_budget: TextureBudget,
}

enum Layer {
    Dir(PathBuf),
    Zip(RefCell<ZipArchive<File>>),
    ZipBytes(InMemoryArchive),
}

enum Recipe {
    Dir(PathBuf),
    Zip(PathBuf),
    ZipBytes(Arc<[u8]>),
}

impl AssetSource {
    pub fn new() -> Self {
        Self {
            layers: Vec::new(),
            recipes: Vec::new(),
            texture_budget: TextureBudget::default(),
        }
    }

    /// Recreate independent readers over the same layers, sharing compressed in-memory bytes.
    pub fn fork(&self) -> Result<Self, MaterialError> {
        let mut source = Self::new();
        source.texture_budget = self.texture_budget.clone();
        for recipe in &self.recipes {
            match recipe {
                Recipe::Dir(path) => source.add_dir(path)?,
                Recipe::Zip(path) => source.add_jar(path)?,
                Recipe::ZipBytes(bytes) => {
                    source
                        .layers
                        .push(Layer::ZipBytes(open_zip_bytes(Arc::clone(bytes))?));
                    source.recipes.push(Recipe::ZipBytes(Arc::clone(bytes)));
                }
            }
        }
        Ok(source)
    }

    /// Limit decoded/generated texture allocations across this source and all
    /// its forks until the last nested guard drops. This does not clear caches.
    pub fn texture_budget_scope(&self, max: u64) -> TextureBudgetScope {
        self.texture_budget.scope(max)
    }

    pub fn check_texture_budget(&self) -> Result<(), MaterialError> {
        self.texture_budget.check()
    }

    pub(crate) fn texture_budget(&self) -> TextureBudget {
        self.texture_budget.clone()
    }

    /// Append a base layer.
    pub fn add_dir(&mut self, path: &Path) -> Result<(), MaterialError> {
        if !path.is_dir() {
            return Err(MaterialError::read(format!(
                "{} is not a directory",
                path.display()
            )));
        }
        self.layers.push(Layer::Dir(path.to_path_buf()));
        self.recipes.push(Recipe::Dir(path.to_path_buf()));
        Ok(())
    }

    /// Append a base layer.
    pub fn add_jar(&mut self, path: &Path) -> Result<(), MaterialError> {
        self.layers.push(Layer::Zip(open_zip(path)?));
        self.recipes.push(Recipe::Zip(path.to_path_buf()));
        Ok(())
    }

    /// Append an in-memory ZIP or jar.
    ///
    /// This is the entry point for hosts without a filesystem, such as
    /// Cloudflare Workers, where the resource pack arrives as bytes from an
    /// assets or object-storage binding.
    pub fn add_zip_bytes(&mut self, bytes: Vec<u8>) -> Result<(), MaterialError> {
        let bytes: Arc<[u8]> = bytes.into();
        self.layers
            .push(Layer::ZipBytes(open_zip_bytes(Arc::clone(&bytes))?));
        self.recipes.push(Recipe::ZipBytes(bytes));
        Ok(())
    }

    /// Append an in-memory overlay ZIP or jar in front of the existing layers.
    pub fn add_overlay_zip_bytes(&mut self, bytes: Vec<u8>) -> Result<(), MaterialError> {
        let bytes: Arc<[u8]> = bytes.into();
        self.layers
            .insert(0, Layer::ZipBytes(open_zip_bytes(Arc::clone(&bytes))?));
        self.recipes.insert(0, Recipe::ZipBytes(bytes));
        Ok(())
    }

    /// Add an overlay directory in front of the existing layers.
    pub fn add_overlay_dir(&mut self, path: &Path) -> Result<(), MaterialError> {
        if !path.is_dir() {
            return Err(MaterialError::read(format!(
                "{} is not a directory",
                path.display()
            )));
        }
        self.layers.insert(0, Layer::Dir(path.to_path_buf()));
        self.recipes.insert(0, Recipe::Dir(path.to_path_buf()));
        Ok(())
    }

    /// Add an overlay zip or jar in front of the existing layers.
    pub fn add_overlay_zip(&mut self, path: &Path) -> Result<(), MaterialError> {
        self.layers.insert(0, Layer::Zip(open_zip(path)?));
        self.recipes.insert(0, Recipe::Zip(path.to_path_buf()));
        Ok(())
    }

    pub fn is_empty(&self) -> bool {
        self.layers.is_empty()
    }

    /// Read a normalized asset path such as
    /// `assets/minecraft/blockstates/stone.json`.
    pub fn read(&self, path: &str) -> Result<Option<Vec<u8>>, MaterialError> {
        let path = normalize_asset_path(path)
            .ok_or_else(|| MaterialError::read(format!("unsafe asset path '{path}'")))?;

        for layer in &self.layers {
            if let Some(bytes) = layer.read(&path, MAX_ASSET_BYTES)? {
                return Ok(Some(bytes));
            }
        }
        Ok(None)
    }

    /// Read a generated Minecraft report whose own layer declares the matching
    /// world version. A client jar's version must not label a separate overlay.
    pub fn read_versioned_report(
        &self,
        path: &str,
        world_version: i32,
    ) -> Result<Option<Vec<u8>>, MaterialError> {
        Ok(self
            .find_versioned_report(path, world_version)?
            .map(|(_, report)| report))
    }

    /// Return the report and its layer index for related same-layer reads.
    pub fn find_versioned_report(
        &self,
        path: &str,
        world_version: i32,
    ) -> Result<Option<(usize, Vec<u8>)>, MaterialError> {
        #[derive(serde::Deserialize)]
        struct Version {
            world_version: i32,
        }

        let path = normalize_report_path(path)?;
        for (index, layer) in self.layers.iter().enumerate() {
            if let Ok(Some(version)) = layer.read("version.json", MAX_ASSET_BYTES)
                && serde_json::from_slice::<Version>(&version)
                    .is_ok_and(|version| version.world_version == world_version)
                && let Some(report) = layer.read(&path, MAX_ASSET_BYTES)?
            {
                return Ok(Some((index, report)));
            }
        }
        Ok(None)
    }

    /// Read a related report from the layer returned by `find_versioned_report`
    /// on this source. The source's layer order must not have changed.
    pub fn read_report_in_layer(
        &self,
        layer: usize,
        path: &str,
    ) -> Result<Option<Vec<u8>>, MaterialError> {
        let layer = self
            .layers
            .get(layer)
            .ok_or_else(|| MaterialError::read("report layer is not in the source"))?;
        layer.read(&normalize_report_path(path)?, MAX_ASSET_BYTES)
    }

    /// List normalized asset paths under `prefix`, in deterministic order.
    pub fn list(&self, prefix: &str) -> Result<Vec<String>, MaterialError> {
        let prefix = prefix.trim_end_matches('/');
        let prefix = normalize_asset_path(prefix)
            .ok_or_else(|| MaterialError::read(format!("unsafe asset prefix '{prefix}'")))?;
        let prefix = format!("{prefix}/");

        let mut paths = std::collections::BTreeSet::new();
        for layer in &self.layers {
            match layer {
                Layer::Dir(root) => list_dir(root, root, &prefix, &mut paths)?,
                Layer::Zip(archive) => list_zip(archive, &prefix, &mut paths)?,
                Layer::ZipBytes(archive) => list_zip(archive, &prefix, &mut paths)?,
            }
        }
        Ok(paths.into_iter().collect())
    }
}

impl Default for AssetSource {
    fn default() -> Self {
        Self::new()
    }
}

impl Layer {
    fn read(&self, path: &str, max_bytes: usize) -> Result<Option<Vec<u8>>, MaterialError> {
        match self {
            Self::Dir(root) => read_dir(root, path, max_bytes),
            Self::Zip(archive) => read_zip(archive, path, max_bytes),
            Self::ZipBytes(archive) => read_zip(archive, path, max_bytes),
        }
    }
}

fn list_dir(
    root: &Path,
    current: &Path,
    prefix: &str,
    paths: &mut std::collections::BTreeSet<String>,
) -> Result<(), MaterialError> {
    let entries = fs::read_dir(current).map_err(|error| {
        MaterialError::read(format!("cannot list {}: {error}", current.display()))
    })?;
    for entry in entries {
        let entry = entry.map_err(|error| {
            MaterialError::read(format!("cannot list {}: {error}", current.display()))
        })?;
        let path = entry.path();
        let metadata = entry.metadata().map_err(|error| {
            MaterialError::read(format!("cannot inspect {}: {error}", path.display()))
        })?;
        if metadata.is_dir() {
            list_dir(root, &path, prefix, paths)?;
        } else if metadata.is_file()
            && let Ok(relative) = path.strip_prefix(root)
        {
            let relative = relative.to_string_lossy().replace('\\', "/");
            if relative.starts_with(prefix) {
                paths.insert(relative);
            }
        }
    }
    Ok(())
}

fn list_zip<R: Read + Seek>(
    archive: &RefCell<ZipArchive<R>>,
    prefix: &str,
    paths: &mut std::collections::BTreeSet<String>,
) -> Result<(), MaterialError> {
    let archive = archive.borrow();
    for name in archive.file_names() {
        let Ok(name) = name else {
            continue;
        };
        if name.starts_with(prefix) && !name.ends_with('/') {
            paths.insert(name.to_string());
        }
    }
    Ok(())
}

fn read_dir(root: &Path, path: &str, max_bytes: usize) -> Result<Option<Vec<u8>>, MaterialError> {
    for candidate in dir_candidates(root, path) {
        let metadata = match fs::metadata(&candidate) {
            Ok(metadata) => metadata,
            Err(_) => continue,
        };
        if !metadata.is_file() {
            continue;
        }

        // Check the size before opening so a large local asset cannot be read
        // into memory just to be rejected afterwards.
        if metadata.len() > max_bytes as u64 {
            return Err(MaterialError::limit(format!(
                "{} is {} bytes, limit is {max_bytes}",
                candidate.display(),
                metadata.len()
            )));
        }

        // Keep the `take` guard for a file that grows between metadata and read.
        let file = File::open(&candidate).map_err(|error| {
            MaterialError::read(format!("cannot read {}: {error}", candidate.display()))
        })?;
        let label = candidate.display().to_string();
        let bytes = read_reader_limited(file, max_bytes, &label, metadata.len() as usize)?;
        return Ok(Some(bytes));
    }
    Ok(None)
}

fn dir_candidates(root: &Path, path: &str) -> Vec<PathBuf> {
    let mut candidates = vec![root.join(path)];

    if let Some(rest) = path.strip_prefix("assets/") {
        candidates.push(root.join(rest));
    }
    if let Some(rest) = path.strip_prefix("assets/minecraft/") {
        candidates.push(root.join(rest));
        candidates.push(root.join("minecraft").join(rest));
    }

    candidates
}

fn read_zip<R: Read + Seek>(
    archive: &RefCell<ZipArchive<R>>,
    path: &str,
    max_bytes: usize,
) -> Result<Option<Vec<u8>>, MaterialError> {
    let mut archive = archive.borrow_mut();

    for candidate in zip_candidates(path) {
        let entry = match archive.by_name(&candidate) {
            Ok(entry) => entry,
            Err(zip::result::ZipError::FileNotFound) => continue,
            Err(error) => {
                return Err(MaterialError::read(format!(
                    "cannot read zip entry {candidate}: {error}"
                )));
            }
        };

        if entry.size() > max_bytes as u64 {
            return Err(MaterialError::limit(format!(
                "zip entry {candidate} is {} bytes, limit is {max_bytes}",
                entry.size()
            )));
        }

        // The uncompressed size in the central directory is untrusted. Bound
        // decompression itself so a crafted zip cannot expand without limit.
        let capacity = entry.size() as usize;
        let label = format!("zip entry {candidate}");
        let bytes = read_reader_limited(entry, max_bytes, &label, capacity)?;
        return Ok(Some(bytes));
    }

    Ok(None)
}

/// Read a stream without buffering more than `max_bytes`.
///
/// The `take` guard is what bounds decompression; the caller's declared size
/// is only used as a capacity hint.
fn read_reader_limited<R: Read>(
    reader: R,
    max_bytes: usize,
    label: &str,
    capacity: usize,
) -> Result<Vec<u8>, MaterialError> {
    let mut bytes = Vec::with_capacity(capacity.min(max_bytes));
    reader
        .take(max_bytes.saturating_add(1) as u64)
        .read_to_end(&mut bytes)
        .map_err(|error| MaterialError::read(format!("cannot read {label}: {error}")))?;
    if bytes.len() > max_bytes {
        return Err(MaterialError::limit(format!(
            "{label} expands beyond {max_bytes} bytes"
        )));
    }
    Ok(bytes)
}

fn zip_candidates(path: &str) -> Vec<String> {
    let mut candidates = vec![path.to_string()];
    if let Some(rest) = path.strip_prefix("assets/") {
        candidates.push(rest.to_string());
    }
    candidates
}

fn open_zip(path: &Path) -> Result<RefCell<ZipArchive<File>>, MaterialError> {
    let file = File::open(path)
        .map_err(|error| MaterialError::read(format!("cannot open {}: {error}", path.display())))?;
    let archive = ZipArchive::new(file).map_err(|error| {
        MaterialError::new(
            MaterialErrorCode::UnsupportedSource,
            format!("{} is not a readable jar/zip: {error}", path.display()),
        )
    })?;
    Ok(RefCell::new(archive))
}

fn open_zip_bytes(bytes: Arc<[u8]>) -> Result<InMemoryArchive, MaterialError> {
    let archive = ZipArchive::new(Cursor::new(bytes)).map_err(|error| {
        MaterialError::new(
            MaterialErrorCode::UnsupportedSource,
            format!("resource pack is not a readable zip: {error}"),
        )
    })?;
    Ok(RefCell::new(archive))
}

fn normalize_report_path(path: &str) -> Result<String, MaterialError> {
    normalize_asset_path(path)
        .filter(|path| path.starts_with("reports/"))
        .ok_or_else(|| MaterialError::read(format!("unsafe report path '{path}'")))
}

fn normalize_asset_path(path: &str) -> Option<String> {
    let path = path.replace('\\', "/");
    if path.is_empty()
        || path.starts_with('/')
        || path.contains(':')
        || path
            .split('/')
            .any(|part| part == ".." || part == "." || part.is_empty())
    {
        return None;
    }
    Some(path)
}

/// Build the normalized path for a namespaced texture, model, or blockstate.
pub fn asset_path(kind: &str, name: &str, extension: &str) -> String {
    let name = name.strip_prefix("minecraft:").unwrap_or(name);
    format!("assets/minecraft/{kind}/{name}.{extension}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn rejects_unsafe_asset_paths() {
        let dir = tempfile::tempdir().unwrap();
        let mut source = AssetSource::new();
        source.add_dir(dir.path()).unwrap();

        assert!(source.read("assets/../secret").is_err());
        assert!(source.read("C:/secret").is_err());
        assert!(source.read("/absolute").is_err());
    }

    #[test]
    fn rejects_oversized_directory_assets_before_reading() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("large.bin"), vec![0u8; 64]).unwrap();

        let error = read_dir(dir.path(), "large.bin", 8).unwrap_err();
        assert_eq!(error.code, MaterialErrorCode::AssetLimit);
    }

    struct CountingReader {
        remaining: usize,
        consumed: usize,
    }

    impl std::io::Read for CountingReader {
        fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
            let count = self.remaining.min(buffer.len());
            buffer[..count].fill(b'x');
            self.remaining -= count;
            self.consumed += count;
            Ok(count)
        }
    }

    #[test]
    fn bounds_reader_reads_to_the_limit_plus_one() {
        let mut reader = CountingReader {
            remaining: 64,
            consumed: 0,
        };

        let error = read_reader_limited(&mut reader, 8, "test", 64).unwrap_err();
        assert_eq!(error.code, MaterialErrorCode::AssetLimit);
        assert_eq!(
            reader.consumed, 9,
            "the reader must stop after limit + 1 bytes"
        );
    }

    #[test]
    fn accepts_a_reader_at_the_exact_limit() {
        let reader = CountingReader {
            remaining: 8,
            consumed: 0,
        };

        let bytes = read_reader_limited(reader, 8, "test", 8).unwrap();
        assert_eq!(bytes.len(), 8);
    }

    #[test]
    fn texture_budget_does_not_apply_to_unrelated_source_groups() {
        let source = AssetSource::new();
        let scope = source.texture_budget_scope(0);
        let independent = AssetSource::new();
        let mut textures = crate::TextureSet::for_source(&independent);
        assert!(
            textures
                .insert_generated_rgba(1, 1, || vec![255; 4])
                .is_some()
        );
        scope.check().unwrap();
    }

    #[test]
    fn in_memory_fork_keeps_overlay_readers_independent() {
        fn pack(value: &[u8]) -> Vec<u8> {
            let mut cursor = Cursor::new(Vec::new());
            {
                let mut writer = zip::ZipWriter::new(&mut cursor);
                writer
                    .start_file(
                        "assets/minecraft/test",
                        zip::write::SimpleFileOptions::default(),
                    )
                    .unwrap();
                writer.write_all(value).unwrap();
                writer.finish().unwrap();
            }
            cursor.into_inner()
        }
        let mut source = AssetSource::new();
        source.add_zip_bytes(pack(b"base")).unwrap();
        source.add_overlay_zip_bytes(pack(b"overlay")).unwrap();
        let mut fork = source.fork().unwrap();
        fork.add_overlay_zip_bytes(pack(b"fork")).unwrap();
        for _ in 0..2 {
            assert_eq!(
                source.read("assets/minecraft/test").unwrap().unwrap(),
                b"overlay"
            );
            assert_eq!(
                fork.read("assets/minecraft/test").unwrap().unwrap(),
                b"fork"
            );
        }
    }

    #[test]
    fn reads_assets_from_an_in_memory_zip() {
        let mut cursor = Cursor::new(Vec::new());
        {
            let mut writer = zip::ZipWriter::new(&mut cursor);
            writer
                .start_file(
                    "assets/minecraft/blockstates/test.json",
                    zip::write::SimpleFileOptions::default(),
                )
                .unwrap();
            writer.write_all(b"{\"variants\":{}}").unwrap();
            writer.finish().unwrap();
        }

        let mut source = AssetSource::new();
        source.add_zip_bytes(cursor.into_inner()).unwrap();
        let bytes = source
            .read("assets/minecraft/blockstates/test.json")
            .unwrap()
            .unwrap();
        assert_eq!(bytes, b"{\"variants\":{}}");
    }

    #[test]
    fn lists_directory_assets_under_a_prefix() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["apple.json", "bow.json"] {
            let path = dir.path().join("assets/minecraft/items").join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, "{}").unwrap();
        }
        let ignored = dir.path().join("assets/minecraft/models/item/apple.json");
        fs::create_dir_all(ignored.parent().unwrap()).unwrap();
        fs::write(ignored, "{}").unwrap();

        let mut source = AssetSource::new();
        source.add_dir(dir.path()).unwrap();
        assert_eq!(
            source.list("assets/minecraft/items").unwrap(),
            vec![
                "assets/minecraft/items/apple.json".to_string(),
                "assets/minecraft/items/bow.json".to_string()
            ]
        );
    }

    #[test]
    fn lists_zip_assets_under_a_prefix() {
        let mut cursor = Cursor::new(Vec::new());
        {
            let mut writer = zip::ZipWriter::new(&mut cursor);
            for name in [
                "assets/minecraft/items/apple.json",
                "assets/minecraft/items/bow.json",
            ] {
                writer
                    .start_file(name, zip::write::SimpleFileOptions::default())
                    .unwrap();
                writer.write_all(b"{}").unwrap();
            }
            writer.finish().unwrap();
        }

        let mut source = AssetSource::new();
        source.add_zip_bytes(cursor.into_inner()).unwrap();
        assert_eq!(
            source.list("assets/minecraft/items/").unwrap(),
            vec![
                "assets/minecraft/items/apple.json".to_string(),
                "assets/minecraft/items/bow.json".to_string()
            ]
        );
    }

    #[test]
    fn rejects_unsafe_asset_list_prefixes() {
        let source = AssetSource::new();
        assert!(source.list("../assets").is_err());
        assert!(source.list("assets//minecraft").is_err());
    }

    #[test]
    fn rejects_oversized_zip_assets_during_decompression() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("pack.zip");
        {
            let file = File::create(&path).unwrap();
            let mut writer = zip::ZipWriter::new(file);
            writer
                .start_file(
                    "assets/minecraft/blockstates/big.json",
                    zip::write::SimpleFileOptions::default(),
                )
                .unwrap();
            writer.write_all(&[b'x'; 64]).unwrap();
            writer.finish().unwrap();
        }

        let archive = open_zip(&path).unwrap();
        let error = read_zip(&archive, "assets/minecraft/blockstates/big.json", 8).unwrap_err();
        assert_eq!(error.code, MaterialErrorCode::AssetLimit);
    }
}

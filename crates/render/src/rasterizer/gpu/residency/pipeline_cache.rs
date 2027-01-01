// Windows Vulkan drivers can key their implicit cache by executable path.
// Share only compiled pipelines, never grid words, camera state or assets.
use std::ffi::OsString;
use std::fs::{self, File};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::{Read, Write};
use std::os::windows::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use windows::Win32::Foundation::{HLOCAL, LocalFree};
use windows::Win32::Security::Cryptography::{
    CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::{FOLDERID_LocalAppData, KF_FLAG_DEFAULT, SHGetKnownFolderPath};

const MAX_BYTES: u64 = 4 << 20;

pub(super) struct Snapshot {
    pub(super) cache: wgpu::PipelineCache,
    destination: Option<(PathBuf, String)>,
}

impl Snapshot {
    pub(super) fn open(context: &super::backend::GpuContext, shader: &str) -> Option<Self> {
        let device = &context.device;
        if !device.features().contains(wgpu::Features::PIPELINE_CACHE) {
            return None;
        }
        let info = context.adapter.get_info();
        let name = wgpu::util::pipeline_cache_key(&info)?;
        let path = local_directory()?.join(&name);
        // This fingerprint expires obsolete entries. DPAPI, not the hash,
        // authenticates the bytes and binds them to the current user.
        let mut hash = DefaultHasher::new();
        info.driver_info.hash(&mut hash);
        shader.hash(&mut hash);
        include_str!("../shaders/drag_bins.wgsl").hash(&mut hash);
        include_str!("../shaders/drag_projection.wgsl").hash(&mut hash);
        let key = format!("Blockscope navigation v1:{name}:{:016x}", hash.finish());
        let saved = load(&path, &key);
        let memory = device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        // SAFETY: Only publish() seals the output of get_data() for this
        // purpose. Never pass a raw file or scene-provided bytes to wgpu.
        // The driver and wgpu further check adapter/format compatibility.
        let cache = unsafe {
            device.create_pipeline_cache(&wgpu::PipelineCacheDescriptor {
                label: Some("navigation"),
                data: saved.as_ref().map(Blob::bytes),
                fallback: true,
            })
        };
        if pollster::block_on(memory.pop()).is_some() {
            return None;
        }
        if std::env::var_os("BLOCKSCOPE_RESIDENCY_TRACE").is_some() {
            eprintln!("navigation pipeline_snapshot={}", saved.is_some());
        }
        Some(Self {
            cache,
            destination: saved.is_none().then_some((path, key)),
        })
    }

    pub(super) fn publish(self) {
        if let Some((path, key)) = self.destination
            && let Some(data) = self.cache.get_data()
            && !data.is_empty()
            && data.len() as u64 <= MAX_BYTES
            && let Some(protected) = crypt(&data, &key, true)
            && protected.bytes().len() as u64 <= MAX_BYTES
        {
            // A read-only profile or a lost write race must not fail a frame.
            let _ = replace(&path, protected.bytes());
        }
    }
}

fn local_directory() -> Option<PathBuf> {
    // SAFETY: the shell returns a NUL-terminated, COM-allocated path. Copy
    // it before freeing it, without assuming the user's path is UTF-8.
    unsafe {
        let raw = SHGetKnownFolderPath(&FOLDERID_LocalAppData, KF_FLAG_DEFAULT, None).ok()?;
        let path = PathBuf::from(OsString::from_wide(raw.as_wide()));
        CoTaskMemFree(Some(raw.0.cast()));
        Some(path.join("Blockscope").join("pipelines"))
    }
}

fn load(path: &Path, key: &str) -> Option<Blob> {
    let file = File::open(path).ok()?;
    let len = file.metadata().ok()?.len();
    if !(1..=MAX_BYTES).contains(&len) {
        return None;
    }
    let mut bytes = vec![0; len as usize];
    file.take(MAX_BYTES).read_exact(&mut bytes).ok()?;
    crypt(&bytes, key, false)
}

fn replace(path: &Path, data: &[u8]) -> std::io::Result<()> {
    let dir = path.parent().unwrap();
    fs::create_dir_all(dir)?;
    let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
    tmp.write_all(data)?;
    tmp.persist(path)?;
    Ok(())
}

struct Blob(CRYPT_INTEGER_BLOB);

impl Blob {
    fn bytes(&self) -> &[u8] {
        // SAFETY: DPAPI returned this non-empty allocation and it lives
        // until Drop. No caller receives a mutable reference to its bytes.
        unsafe { std::slice::from_raw_parts(self.0.pbData, self.0.cbData as usize) }
    }
}

impl Drop for Blob {
    fn drop(&mut self) {
        // SAFETY: DPAPI transfers ownership of its output to LocalFree.
        unsafe {
            let _ = LocalFree(Some(HLOCAL(self.0.pbData.cast())));
        }
    }
}

fn crypt(bytes: &[u8], key: &str, seal: bool) -> Option<Blob> {
    let input = |data: &[u8]| CRYPT_INTEGER_BLOB {
        cbData: data.len() as u32,
        pbData: data.as_ptr().cast_mut(),
    };
    let source = input(bytes);
    let purpose = input(key.as_bytes());
    let mut out = CRYPT_INTEGER_BLOB::default();
    // SAFETY: both input slices live through the synchronous call. The API
    // reads them despite the legacy mutable fields in CRYPT_INTEGER_BLOB.
    unsafe {
        if seal {
            CryptProtectData(
                &source,
                None,
                Some(&purpose),
                None,
                None,
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
        } else {
            CryptUnprotectData(
                &source,
                None,
                Some(&purpose),
                None,
                None,
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
        }
    }
    .ok()?;
    (out.cbData != 0 && u64::from(out.cbData) <= MAX_BYTES).then_some(Blob(out))
}

#[test]
fn rejects_tampered_truncated_or_foreign_snapshots() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("snapshot");
    let data = b"isolated snapshot test";
    let blob = crypt(data, "test", true).unwrap();
    replace(&path, blob.bytes()).unwrap();
    assert_eq!(load(&path, "test").unwrap().bytes(), data);
    assert!(load(&path, "other driver").is_none());
    let mut damaged = blob.bytes().to_vec();
    let mid = damaged.len() / 2;
    damaged[mid] ^= 1;
    replace(&path, &damaged).unwrap();
    assert!(load(&path, "test").is_none());
    replace(&path, &damaged[..mid]).unwrap();
    assert!(load(&path, "test").is_none());
    File::create(&path).unwrap().set_len(MAX_BYTES + 1).unwrap();
    assert!(load(&path, "test").is_none());
}

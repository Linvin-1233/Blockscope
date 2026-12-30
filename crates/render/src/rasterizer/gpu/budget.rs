use std::ffi::OsStr;
use wgpu::{AdapterInfo, DeviceType};

/// Fraction of adapter VRAM available to this process. Render targets, chunk
/// staging, readback, and the atlas cache all share it with other applications,
/// so the engine keeps a fixed headroom instead of filling the card.
pub(super) const WORKING_SET_PERCENT: u64 = 60;

/// Conservative lower bounds when the platform cannot report VRAM. Discrete
/// cards are assumed to have at least 2 GiB and integrated/virtual adapters at
/// least 1 GiB of usable GPU memory. An over-estimate is safe because a failed
/// pre-draw allocation returns `BACKEND_UNAVAILABLE` and `auto` falls back.
const DISCRETE_FLOOR_BYTES: u64 = 2 * 1024 * 1024 * 1024;
const INTEGRATED_FLOOR_BYTES: u64 = 1024 * 1024 * 1024;
const OTHER_FLOOR_BYTES: u64 = 1024 * 1024 * 1024;

/// Atlas cache share of the working set. The rest is left for targets, staging,
/// readback, and next-frame headroom.
const ATLAS_CACHE_DIVISOR: u64 = 4;
const MIN_ATLAS_CACHE_BYTES: u64 = 64 * 1024 * 1024;
const MAX_ATLAS_CACHE_BYTES: u64 = 512 * 1024 * 1024;

/// The application-level override used by deployments and tests on platforms
/// without a VRAM query.
const VRAM_OVERRIDE: &str = "BLOCKSCOPE_GPU_VRAM_BYTES";

pub(super) fn working_set_bytes(vram_bytes: u64) -> u64 {
    vram_bytes.saturating_mul(WORKING_SET_PERCENT) / 100
}

/// Where the adapter memory number came from. Kept in diagnostics so a
/// deployment can tell a real probe from the conservative floor.
#[allow(dead_code)] // Platform variants are compiled on every host for diagnostics.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum VramSource {
    Override,
    LinuxSysfs,
    WindowsDxgi,
    MetalWorkingSet,
    Floor,
}

impl VramSource {
    pub(super) const fn as_str(self) -> &'static str {
        match self {
            Self::Override => "override",
            Self::LinuxSysfs => "linux-sysfs",
            Self::WindowsDxgi => "windows-dxgi",
            Self::MetalWorkingSet => "metal-working-set",
            Self::Floor => "floor",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct VramInfo {
    pub(super) bytes: u64,
    pub(super) source: VramSource,
}

/// Best-effort VRAM lower bound for an adapter.
///
/// `BLOCKSCOPE_GPU_VRAM_BYTES` always wins. Linux reads sysfs; Windows asks
/// DXGI for the adapter's dedicated video memory; other platforms keep the
/// conservative floor.
pub(super) fn detect_vram_bytes(adapter: &AdapterInfo) -> VramInfo {
    if let Some(bytes) = parse_override(std::env::var_os(VRAM_OVERRIDE).as_deref()) {
        return VramInfo {
            bytes,
            source: VramSource::Override,
        };
    }

    #[cfg(target_os = "linux")]
    if let Some(bytes) = linux_vram_bytes() {
        return VramInfo {
            bytes,
            source: VramSource::LinuxSysfs,
        };
    }

    #[cfg(windows)]
    if let Some(bytes) = windows_vram_bytes(adapter) {
        return VramInfo {
            bytes,
            source: VramSource::WindowsDxgi,
        };
    }

    // Apple Silicon shares system memory. The generic 1 GiB fallback left
    // only 110 MiB for a 4K grid, forcing even 000007 into an overview.
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    if adapter.backend == wgpu::Backend::Metal {
        use objc2_metal::{MTLCreateSystemDefaultDevice, MTLDevice};
        if let Some(device) = MTLCreateSystemDefaultDevice()
            && device.hasUnifiedMemory()
            && device.recommendedMaxWorkingSetSize() > 0
        {
            return VramInfo {
                bytes: device.recommendedMaxWorkingSetSize(),
                source: VramSource::MetalWorkingSet,
            };
        }
    }
    VramInfo {
        bytes: floor_bytes(adapter.device_type),
        source: VramSource::Floor,
    }
}

fn parse_override(value: Option<&OsStr>) -> Option<u64> {
    let value = value?.to_str()?;
    let bytes = value.trim().parse::<u64>().ok()?;
    (bytes > 0).then_some(bytes)
}

fn floor_bytes(device_type: DeviceType) -> u64 {
    match device_type {
        DeviceType::DiscreteGpu => DISCRETE_FLOOR_BYTES,
        DeviceType::IntegratedGpu | DeviceType::VirtualGpu => INTEGRATED_FLOOR_BYTES,
        _ => OTHER_FLOOR_BYTES,
    }
}

// The adapter selection below is only called from the Windows DXGI probe,
// but its matching rules are unit-tested on every platform.
#[cfg(any(windows, test))]
struct AdapterKey {
    vendor: u32,
    device: u32,
    name: String,
}

#[cfg(any(windows, test))]
struct MemoryAdapter {
    vendor: u32,
    device: u32,
    name: String,
    dedicated_video_memory: u64,
}

/// Pick the memory value for the adapter wgpu selected. Vendor/device is the
/// strongest signal; an exact name is the fallback for adapters whose IDs are
/// not populated. An unrelated adapter is rejected rather than guessed.
#[cfg(any(windows, test))]
fn select_adapter_vram(key: AdapterKey, adapters: &[MemoryAdapter]) -> Option<u64> {
    let by_id =
        |adapter: &&MemoryAdapter| adapter.vendor == key.vendor && adapter.device == key.device;
    let by_name = |adapter: &&MemoryAdapter| {
        !key.name.is_empty() && adapter.name.eq_ignore_ascii_case(&key.name)
    };

    let candidates: Vec<&MemoryAdapter> = if adapters.iter().any(|adapter| by_id(&adapter)) {
        adapters.iter().filter(by_id).collect()
    } else if adapters.iter().any(|adapter| by_name(&adapter)) {
        adapters.iter().filter(by_name).collect()
    } else {
        return None;
    };

    candidates
        .iter()
        .map(|adapter| adapter.dedicated_video_memory)
        .filter(|bytes| *bytes > 0)
        .max()
}

#[cfg(windows)]
fn windows_vram_bytes(adapter: &AdapterInfo) -> Option<u64> {
    use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory1};

    let factory: IDXGIFactory1 = unsafe { CreateDXGIFactory1().ok()? };
    let mut adapters = Vec::new();
    for index in 0..32 {
        let Ok(adapter1) = (unsafe { factory.EnumAdapters1(index) }) else {
            break;
        };
        let Ok(desc) = (unsafe { adapter1.GetDesc1() }) else {
            continue;
        };
        let name = String::from_utf16_lossy(&desc.Description);
        adapters.push(MemoryAdapter {
            vendor: desc.VendorId,
            device: desc.DeviceId,
            name: name.trim_end_matches('\0').trim().to_string(),
            dedicated_video_memory: desc.DedicatedVideoMemory as u64,
        });
    }

    select_adapter_vram(
        AdapterKey {
            vendor: adapter.vendor,
            device: adapter.device,
            name: adapter.name.clone(),
        },
        &adapters,
    )
}

pub(super) fn atlas_cache_budget(working_set_bytes: u64) -> u64 {
    if working_set_bytes == 0 {
        return MIN_ATLAS_CACHE_BYTES;
    }
    (working_set_bytes / ATLAS_CACHE_DIVISOR).clamp(MIN_ATLAS_CACHE_BYTES, MAX_ATLAS_CACHE_BYTES)
}

/// Bytes retained by one session: per-view color/depth/WBOIT targets, one
/// readback buffer and pixel copy per view, three staging slots, and the atlas.
pub(super) fn estimate_session_bytes(
    width: u32,
    height: u32,
    views: usize,
    wboit: bool,
    max_instance_batch_bytes: u64,
    staging_slots: u64,
    atlas_bytes: u64,
) -> u64 {
    let pixels = u64::from(width) * u64::from(height);
    let row_stride = align_to(
        width as usize * 4,
        wgpu::COPY_BYTES_PER_ROW_ALIGNMENT as usize,
    ) as u64;
    let readback = row_stride * u64::from(height);

    // Rgba8 color + Depth32Float depth, plus two Rgba16Float WBOIT targets.
    let targets = if wboit {
        pixels * (4 + 4 + 16)
    } else {
        pixels * (4 + 4)
    };
    let per_view = targets + readback;
    per_view
        .saturating_mul(views.max(1) as u64)
        .saturating_add(max_instance_batch_bytes.saturating_mul(staging_slots))
        .saturating_add(atlas_bytes)
}

fn align_to(value: usize, alignment: usize) -> usize {
    value.div_ceil(alignment) * alignment
}

#[cfg(target_os = "linux")]
fn linux_vram_bytes() -> Option<u64> {
    let entries = std::fs::read_dir("/sys/class/drm").ok()?;
    let mut best = 0u64;
    for entry in entries.flatten() {
        let path = entry.path().join("device/mem_info_vram_total");
        let Ok(value) = std::fs::read_to_string(path) else {
            continue;
        };
        let Ok(bytes) = value.trim().parse::<u64>() else {
            continue;
        };
        best = best.max(bytes);
    }
    (best > 0).then_some(best)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn working_set_is_60_percent() {
        assert_eq!(working_set_bytes(4 * 1024 * 1024 * 1024), 2_576_980_377);
        assert_eq!(working_set_bytes(0), 0);
    }

    #[test]
    fn atlas_budget_is_bounded() {
        assert_eq!(atlas_cache_budget(0), MIN_ATLAS_CACHE_BYTES);
        assert_eq!(
            atlas_cache_budget(10 * 1024 * 1024 * 1024),
            MAX_ATLAS_CACHE_BYTES
        );
    }

    #[test]
    fn session_estimate_scales_with_views_and_wboit() {
        let one = estimate_session_bytes(2048, 2048, 1, true, 32 * 1024 * 1024, 3, 0);
        let two = estimate_session_bytes(2048, 2048, 2, true, 32 * 1024 * 1024, 3, 0);
        assert!(two > one);
        assert_eq!(two - one, one - 3 * 32 * 1024 * 1024);

        let without = estimate_session_bytes(2048, 2048, 1, false, 32 * 1024 * 1024, 3, 0);
        assert_eq!(one - without, 2048u64 * 2048 * 16);
    }

    #[test]
    fn session_estimate_includes_alignment_and_atlas() {
        // 1024 px wide is already 4096 bytes, a multiple of the 256-byte
        // copy-row alignment; 1000 px is not.
        let aligned = estimate_session_bytes(1000, 10, 1, false, 0, 0, 0);
        let row_stride = align_to(1000 * 4, 256) as u64;
        assert_eq!(aligned, 1000u64 * 10 * 8 + row_stride * 10);
        assert_eq!(
            estimate_session_bytes(1000, 10, 1, false, 0, 0, 1234),
            aligned + 1234
        );
    }

    #[test]
    fn vram_source_names_are_stable() {
        assert_eq!(VramSource::Override.as_str(), "override");
        assert_eq!(VramSource::LinuxSysfs.as_str(), "linux-sysfs");
        assert_eq!(VramSource::WindowsDxgi.as_str(), "windows-dxgi");
        assert_eq!(VramSource::Floor.as_str(), "floor");
    }

    #[test]
    fn override_parsing_requires_a_positive_integer() {
        assert_eq!(
            parse_override(Some(OsStr::new("8589934592"))),
            Some(8 << 30)
        );
        assert_eq!(parse_override(Some(OsStr::new(" 0 "))), None);
        assert_eq!(parse_override(Some(OsStr::new("nope"))), None);
        assert_eq!(parse_override(None), None);
    }

    #[test]
    fn adapter_selection_prefers_matching_vendor_and_device() {
        let adapters = [
            MemoryAdapter {
                vendor: 0x10de,
                device: 0x1f08,
                name: "NVIDIA GeForce RTX 2060".to_string(),
                dedicated_video_memory: 6 << 30,
            },
            MemoryAdapter {
                vendor: 0x10de,
                device: 0x2182,
                name: "NVIDIA GeForce GTX 1650 SUPER".to_string(),
                dedicated_video_memory: 4 << 30,
            },
        ];
        let key = AdapterKey {
            vendor: 0x10de,
            device: 0x2182,
            name: "NVIDIA GeForce GTX 1650 SUPER".to_string(),
        };

        assert_eq!(select_adapter_vram(key, &adapters), Some(4 << 30));
    }

    #[test]
    fn adapter_selection_falls_back_to_a_matching_name() {
        let adapters = [MemoryAdapter {
            vendor: 0,
            device: 0,
            name: "NVIDIA GeForce RTX 4070".to_string(),
            dedicated_video_memory: 12 << 30,
        }];
        let key = AdapterKey {
            vendor: 0,
            device: 0,
            name: "NVIDIA GeForce RTX 4070".to_string(),
        };

        assert_eq!(select_adapter_vram(key, &adapters), Some(12 << 30));
    }

    #[test]
    fn adapter_selection_rejects_an_unrelated_adapter() {
        let adapters = [MemoryAdapter {
            vendor: 0x8086,
            device: 0x46a6,
            name: "Intel Iris Xe Graphics".to_string(),
            dedicated_video_memory: 1 << 30,
        }];
        let key = AdapterKey {
            vendor: 0x10de,
            device: 0x2182,
            name: "NVIDIA GeForce GTX 1650 SUPER".to_string(),
        };

        assert_eq!(select_adapter_vram(key, &adapters), None);
    }

    #[test]
    fn adapter_selection_ignores_zero_dedicated_memory() {
        let adapters = [MemoryAdapter {
            vendor: 0x10de,
            device: 0x2182,
            name: "NVIDIA GeForce GTX 1650 SUPER".to_string(),
            dedicated_video_memory: 0,
        }];
        let key = AdapterKey {
            vendor: 0x10de,
            device: 0x2182,
            name: "NVIDIA GeForce GTX 1650 SUPER".to_string(),
        };

        assert_eq!(select_adapter_vram(key, &adapters), None);
    }
}

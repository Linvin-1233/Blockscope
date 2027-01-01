use std::{env, fs, path::PathBuf};

// NVIDIA's Vulkan loader can spend longer opening a shared shader cache than
// compiling a cold pipeline. Keep its index local to these executables. Other
// drivers ignore the variable; never redirect a user-configured cache.
pub(super) fn configure() {
    const KEY: &str = "__GL_SHADER_DISK_CACHE_PATH";
    if env::var_os(KEY).is_some()
        || env::var_os("__GL_SHADER_DISK_CACHE").is_some()
        || env::var_os("BLOCKSCOPE_DRAG_DX12").is_some()
    {
        return;
    }
    let Some(root) = env::var_os("LOCALAPPDATA").map(PathBuf::from) else {
        return;
    };
    if !root.is_absolute() {
        return;
    }
    let dir = root.join("Blockscope").join("nvidia");
    if fs::create_dir_all(&dir).is_ok() {
        // SAFETY: set_var is thread-safe on Windows. This module is Windows-only
        // and both programs configure the process before starting the GPU.
        unsafe { env::set_var(KEY, dir) };
    }
}

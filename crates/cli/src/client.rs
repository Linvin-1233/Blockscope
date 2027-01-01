//! Local Java Edition client discovery for stills and the native viewer.
use blockscope_material::AssetSource;
use std::path::PathBuf;

#[derive(serde::Deserialize)]
pub struct Version {
    pub world_version: i32,
    #[serde(default)]
    pub id: String,
}

pub fn version(source: &AssetSource) -> Option<Version> {
    serde_json::from_slice(&source.read("version.json").ok()??).ok()
}

pub struct Client {
    pub path: PathBuf,
    pub version: Version,
    pub source: AssetSource,
}

// Only inspect loose jars and launcher version folders, never an instance tree.
pub fn select(roots: &[PathBuf], target: i32) -> Option<Client> {
    let mut paths = Vec::new();
    for root in roots {
        let Ok(entries) = root.read_dir() else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                if let Ok(files) = path.read_dir() {
                    paths.extend(files.flatten().map(|file| file.path()));
                }
            } else {
                paths.push(path);
            }
        }
    }
    paths.retain(|path| {
        path.extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("jar"))
    });
    paths.sort_unstable();
    paths.dedup();
    paths.sort_by_key(|path| modified(path));
    let mut best = None;
    let mut score: Option<(bool, u32, i32)> = None;
    for path in paths {
        let customized = modified(&path);
        if customized && score.is_some_and(|(modified, _, _)| !modified) {
            break;
        }
        let mut source = AssetSource::new();
        if !path.is_file() || source.add_jar(&path).is_err() {
            continue;
        }
        let Some(version) = version(&source) else {
            continue;
        };
        let world = version.world_version;
        let rank = (customized, world.abs_diff(target), world);
        if score.is_none_or(|old| rank < old) {
            score = Some(rank);
            best = Some(Client {
                path,
                version,
                source,
            });
            if world == target {
                break;
            }
        }
    }
    best
}

fn modified(path: &std::path::Path) -> bool {
    path.components().rev().take(2).any(|part| {
        let name = part.as_os_str().to_string_lossy().to_ascii_lowercase();
        ["forge", "optifine", "fabric", "quilt", "liteloader"]
            .iter()
            .any(|marker| name.contains(marker))
    })
}

pub fn installed() -> Vec<PathBuf> {
    locations(std::env::consts::OS, |key| {
        std::env::var_os(key).map(PathBuf::from)
    })
}

fn locations(os: &str, env: impl Fn(&str) -> Option<PathBuf>) -> Vec<PathBuf> {
    let home = env(if os == "windows" {
        "USERPROFILE"
    } else {
        "HOME"
    });
    let mut roots = Vec::new();
    let mut launchers = Vec::new();
    if let Some(home) = &home {
        roots.push(home.join("curseforge/minecraft/Install/versions"));
        launchers.push(home.clone());
        match os {
            "macos" => {
                let support = home.join("Library/Application Support");
                roots.push(support.join("minecraft/versions"));
                launchers.push(support);
            }
            "linux" => {
                roots.push(home.join(".minecraft/versions"));
                launchers.push(env("XDG_DATA_HOME").unwrap_or_else(|| home.join(".local/share")));
                launchers.push(home.join(".var/app/org.prismlauncher.PrismLauncher/data"));
                launchers.push(home.join(".var/app/com.modrinth.ModrinthApp/data"));
                roots.push(home.join(".multimc/libraries/com/mojang/minecraft"));
            }
            _ => {}
        }
    }
    if os == "windows" {
        if let Some(roaming) = env("APPDATA") {
            roots.push(roaming.join(".minecraft/versions"));
            launchers.push(roaming);
        }
        launchers.extend(env("LOCALAPPDATA"));
    }
    for base in launchers {
        for launcher in ["PrismLauncher", "MultiMC"] {
            roots.push(base.join(launcher).join("libraries/com/mojang/minecraft"));
        }
        for launcher in ["com.modrinth.theseus", "ModrinthApp"] {
            roots.push(base.join(launcher).join("meta/versions"));
        }
        roots.push(base.join("CurseForge/Minecraft/Install/versions"));
    }
    roots
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_roots_use_roaming_local_and_profile() {
        let tmp = tempfile::tempdir().unwrap();
        let roots = locations("windows", |key| Some(tmp.path().join(key)));
        for expected in [
            "APPDATA/.minecraft/versions",
            "APPDATA/PrismLauncher/libraries/com/mojang/minecraft",
            "LOCALAPPDATA/MultiMC/libraries/com/mojang/minecraft",
            "APPDATA/com.modrinth.theseus/meta/versions",
            "USERPROFILE/curseforge/minecraft/Install/versions",
        ] {
            assert!(roots.contains(&tmp.path().join(expected)), "{expected}");
        }
    }
}

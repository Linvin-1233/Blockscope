use crate::{AssetArgs, CliError};
use blockscope_cli::client;
use blockscope_material::AssetSource;

pub(super) struct Textures {
    pub source: AssetSource,
    pub label: String,
}

pub(super) fn resolve(args: &mut AssetArgs, target: i32) -> Result<Textures, CliError> {
    let mut source = AssetSource::new();
    let version = match &args.client_jar {
        Some(path) if !path.is_dir() => {
            source.add_jar(path)?;
            client::version(&source)
        }
        None if args.assets.is_some() => None,
        directory => {
            let roots = directory
                .as_ref()
                .map_or_else(client::installed, |path| vec![path.clone()]);
            if let Some(selected) = client::select(&roots, target) {
                args.client_jar = Some(selected.path);
                source = selected.source;
                Some(selected.version)
            } else {
                let location = directory.as_ref().map_or_else(
                    || "launcher folders".to_string(),
                    |p| p.display().to_string(),
                );
                let fallback = if args.resource_pack.is_some() || args.assets.is_some() {
                    "supplied assets only"
                } else {
                    "built-in colors"
                };
                eprintln!(
                    "warning: no readable Minecraft client jar with world_version in {location}; using {fallback}. Specify --jar <client.jar>."
                );
                args.client_jar = None;
                None
            }
        }
    };
    let mut label = match version {
        Some(v) => {
            let name = if v.id.is_empty() {
                format!("data version {}", v.world_version)
            } else {
                v.id
            };
            if v.world_version != target {
                eprintln!(
                    "warning: schematic data version {target}; using Minecraft {name} (data version {})",
                    v.world_version
                );
            }
            format!("Minecraft {name}")
        }
        None if args.client_jar.is_some() => {
            args.client_jar.as_ref().unwrap().display().to_string()
        }
        None if args.assets.is_some() => "local assets".to_owned(),
        None => "built-in colors".to_owned(),
    };
    if args.resource_pack.is_some() {
        label.push_str(" + resource pack");
    }
    Ok(Textures { source, label })
}

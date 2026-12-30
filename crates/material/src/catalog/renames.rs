use crate::json::BlockstateFile;
use crate::{AssetSource, MaterialError};

// Java Edition block registry differences: github.com/misode/mcmeta
// <release>-summary/registries/data.json and client assets/minecraft/blockstates.
const RENAMES: &[(&str, &str)] = &[
    ("grass_path", "dirt_path"), // 1.17
    ("grass", "short_grass"),    // 1.20.3
    ("chain", "iron_chain"),     // 1.21.9
];

pub(super) fn read_blockstate(
    source: &AssetSource,
    path: &str,
) -> Result<Option<BlockstateFile>, MaterialError> {
    let read = |id: &str| {
        source
            .read(&format!("assets/minecraft/blockstates/{id}.json"))?
            .map(|bytes| {
                serde_json::from_slice::<BlockstateFile>(&bytes)
                    .map_err(|err| MaterialError::json(err.to_string()))
            })
            .transpose()
    };
    if let Some(file) = read(path)? {
        return Ok(Some(file));
    }
    for &(old, new) in RENAMES {
        if path == old {
            return read(new);
        }
        if path == new {
            return read(old);
        }
    }
    if path == "water_cauldron" {
        // A pre-1.17 pack defines all four levels in the same blockstate.
        return Ok(read("cauldron")?.filter(|file| file.variants.contains_key("level=0")));
    }
    Ok(None)
}

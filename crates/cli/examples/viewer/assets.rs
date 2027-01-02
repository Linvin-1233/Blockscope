use blockscope_material::{AssetSource, MaterialError, MaterialSet};
use std::path::PathBuf;
use std::thread::{Builder, JoinHandle};

// A specific jar can be indexed before the schematic's data version is known.
pub(super) fn start(
    path: PathBuf,
) -> std::io::Result<JoinHandle<Result<MaterialSet, MaterialError>>> {
    Builder::new().spawn(move || {
        let mut source = AssetSource::new();
        source.add_jar(&path)?;
        MaterialSet::open(source)
    })
}

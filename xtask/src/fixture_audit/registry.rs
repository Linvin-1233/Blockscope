use blockscope_entity::EntityCatalog;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Registry {
    pub versions: Vec<Release>,
    pub available_versions: usize,
    pub complete: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Release {
    pub label: String,
    pub data_version: i32,
    status: &'static str,
    registered: Option<usize>,
    #[serde(skip)]
    pub report: Option<Report>,
}

#[derive(Debug, Deserialize)]
pub(super) struct Report {
    #[serde(rename = "minecraft:block_entity_type")]
    pub types: Entries,
    #[serde(rename = "minecraft:block")]
    pub blocks: Entries,
}

#[derive(Debug, Deserialize)]
pub(super) struct Entries {
    pub entries: BTreeMap<String, Entry>,
}

#[derive(Debug, Deserialize)]
pub(super) struct Entry {
    #[serde(rename = "protocol_id")]
    _protocol_id: u32,
}

impl Registry {
    pub fn load(root: &Path, catalog: &EntityCatalog) -> Self {
        let mut registry = Self::default();
        for (label, version) in catalog.versions() {
            let path = root.join(label).join("reports/registries.json");
            let (status, report) = match fs::read(path) {
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => ("missing", None),
                Err(_) => ("unreadable", None),
                Ok(bytes) => match serde_json::from_slice::<Report>(&bytes) {
                    Ok(report) if report.types.valid() && report.blocks.valid() => {
                        registry.available_versions += 1;
                        ("available", Some(report))
                    }
                    _ => ("invalid", None),
                },
            };
            registry.versions.push(Release {
                label: label.clone(),
                data_version: *version,
                status,
                registered: report.as_ref().map(|r| r.types.entries.len()),
                report,
            });
        }
        registry.complete = registry.available_versions != 0
            && registry.available_versions == registry.versions.len();
        registry
    }

    pub fn for_version(&self, version: i32) -> Option<&Report> {
        self.versions
            .iter()
            .find(|r| r.data_version == version)?
            .report
            .as_ref()
    }
}

impl Entries {
    fn valid(&self) -> bool {
        !self.entries.is_empty()
            && self
                .entries
                .keys()
                .all(|id| id.starts_with("minecraft:") && safe_id(id).is_some())
    }
}

pub(super) fn safe_id(id: &str) -> Option<&str> {
    let valid = |s: &str| {
        !s.is_empty()
            && s.bytes()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || b"_.-".contains(&c))
    };
    let (namespace, path) = id.split_once(':').unwrap_or(("minecraft", id));
    (id.len() <= 128 && valid(namespace) && path.split('/').all(valid)).then_some(id)
}

pub(super) fn canonical_id(id: &str) -> String {
    if id.contains(':') {
        id.to_owned()
    } else {
        format!("minecraft:{id}")
    }
}

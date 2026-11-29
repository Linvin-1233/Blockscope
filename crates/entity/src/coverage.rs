use crate::entity_type::EntityCategory;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CoverageGap {
    pub entity_id: String,
    pub variant_id: Option<String>,
    pub kind: String,
    pub source_version: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CoverageReport {
    pub entity_count: u64,
    pub variant_count: u64,
    pub family_count: u64,
    pub reviewed_entities: u64,
    pub reviewed_variants: u64,
    pub reviewed_families: u64,
    pub unreviewed: Vec<CoverageGap>,
    pub special_handlers: BTreeSet<String>,
    pub missing_handlers: Vec<String>,
    pub by_category: BTreeMap<EntityCategory, u64>,
}

impl CoverageReport {
    pub fn is_complete(&self) -> bool {
        self.unreviewed.is_empty() && self.missing_handlers.is_empty()
    }
}

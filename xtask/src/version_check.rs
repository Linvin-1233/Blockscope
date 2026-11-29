//! Machine-readable per-version entity verification status.
//!
//! A `version_fallback` count only proves that an entity has a record for a
//! release. It says nothing about whether the referenced model family was
//! compared against that release's baked layers. This module keeps every family
//! used by a release explicit, so CI fails when a new unverified reference
//! appears. Known gaps are budgeted rather than silently accepted.

use crate::error::{Error, Result};
use blockscope_entity::{EntityCatalog, VariantModel};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};

const MATRIX_JSON: &str = include_str!("../data/version_verification.json");
const SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct MatrixFile {
    schema_version: u32,
    versions: Vec<VersionMatrix>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct VersionMatrix {
    label: String,
    data_version: i32,
    gap_budget: usize,
    families: BTreeMap<String, FamilyVerification>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum VerificationStatus {
    VerifiedMatch,
    VerifiedLegacy,
    VerifiedRenderer,
    VerifiedNoGeometry,
    ExplicitGap,
    Unverified,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct FamilyVerification {
    status: VerificationStatus,
    #[serde(default)]
    layers: Vec<String>,
    #[serde(default)]
    reason: Option<String>,
    #[serde(default)]
    evidence: Option<String>,
}

#[derive(Debug, Default)]
struct CheckReport {
    used: BTreeSet<String>,
    missing: Vec<String>,
    unverified: Vec<String>,
    stale: Vec<String>,
    gaps: Vec<String>,
    invalid: Vec<String>,
    gap_budget: usize,
    status_counts: BTreeMap<&'static str, usize>,
}

impl CheckReport {
    fn counts(&self) -> BTreeMap<&'static str, usize> {
        let mut out = self.status_counts.clone();
        for status in [
            "verified-match",
            "verified-legacy",
            "verified-renderer",
            "verified-no-geometry",
            "explicit-gap",
            "unverified",
        ] {
            out.entry(status).or_default();
        }
        *out.entry("unverified").or_default() += self.missing.len();
        out
    }
}

pub fn check(label: &str, require_complete: bool) -> Result<()> {
    let catalog = EntityCatalog::builtin().map_err(|error| Error::message(error.to_string()))?;
    let matrix: MatrixFile = serde_json::from_str(MATRIX_JSON)
        .map_err(|error| Error::message(format!("invalid version verification matrix: {error}")))?;
    let report = evaluate(catalog, &matrix, label, require_complete)?;
    print_report(label, &report);
    if !report.missing.is_empty()
        || !report.unverified.is_empty()
        || !report.stale.is_empty()
        || !report.invalid.is_empty()
    {
        return Err(Error::message(
            "entity version verification is incomplete; see the report above",
        ));
    }
    if report.gaps.len() > report.gap_budget {
        return Err(Error::message(format!(
            "entity version gap budget exceeded for {label}: {} > {}",
            report.gaps.len(),
            report.gap_budget
        )));
    }
    if require_complete && !report.gaps.is_empty() {
        return Err(Error::message(format!(
            "entity version {label} still has {} explicit gap(s)",
            report.gaps.len()
        )));
    }
    if report.gaps.len() < report.gap_budget {
        println!(
            "note: gap budget {} is higher than the actual {}; lower it in xtask/data/version_verification.json",
            report.gap_budget,
            report.gaps.len()
        );
    }
    Ok(())
}

/// Families that can be compared directly against the release's baked layers.
///
/// Renderer-verified and explicit-gap entries are skipped because there is no
/// one-to-one layer mapping for them.
pub fn audit_entries(label: &str) -> Result<Vec<(String, Vec<String>)>> {
    let matrix: MatrixFile = serde_json::from_str(MATRIX_JSON)
        .map_err(|error| Error::message(format!("invalid version verification matrix: {error}")))?;
    let Some(version) = matrix.versions.iter().find(|entry| entry.label == label) else {
        return Err(Error::message(format!(
            "no version verification entry for {label}"
        )));
    };
    Ok(version
        .families
        .iter()
        .filter(|(_, verification)| {
            matches!(
                verification.status,
                VerificationStatus::VerifiedMatch | VerificationStatus::VerifiedLegacy
            ) && !verification.layers.is_empty()
        })
        .map(|(family, verification)| (family.clone(), verification.layers.clone()))
        .collect())
}

fn evaluate(
    catalog: &EntityCatalog,
    matrix: &MatrixFile,
    label: &str,
    _require_complete: bool,
) -> Result<CheckReport> {
    if matrix.schema_version != SCHEMA_VERSION {
        return Err(Error::message(format!(
            "version verification matrix uses schema {} , expected {}",
            matrix.schema_version, SCHEMA_VERSION
        )));
    }
    let Some(version) = matrix.versions.iter().find(|entry| entry.label == label) else {
        return Err(Error::message(format!(
            "no version verification entry for {label}"
        )));
    };
    let Some((_, data_version)) = catalog
        .versions()
        .iter()
        .find(|(catalog_label, _)| catalog_label == label)
    else {
        return Err(Error::message(format!(
            "catalog has no data version for {label}"
        )));
    };
    if *data_version != version.data_version {
        return Err(Error::message(format!(
            "version verification {label} uses data version {} but the catalog uses {}",
            version.data_version, data_version
        )));
    }

    let mut report = CheckReport {
        gap_budget: version.gap_budget,
        ..CheckReport::default()
    };
    for entity_type in catalog.entity_types() {
        if !entity_type.versions.contains(*data_version) {
            continue;
        }
        for variant in &entity_type.variants {
            if let VariantModel::Parts(parts) = &variant.model {
                report.used.insert(parts.family.clone());
            }
        }
    }

    for family in &report.used {
        let Some(verification) = version.families.get(family) else {
            report.missing.push(family.clone());
            continue;
        };
        *report
            .status_counts
            .entry(status_name(verification.status))
            .or_default() += 1;
        match verification.status {
            VerificationStatus::Unverified => report.unverified.push(family.clone()),
            VerificationStatus::VerifiedMatch | VerificationStatus::VerifiedLegacy => {
                if verification.layers.is_empty() {
                    report.invalid.push(format!(
                        "{family}: {} requires at least one layer",
                        status_name(verification.status)
                    ));
                }
                if verification.status == VerificationStatus::VerifiedLegacy
                    && catalog
                        .families()
                        .find(|entry| entry.id == *family)
                        .is_none_or(|entry| !entry.source_version.starts_with(label))
                {
                    report.invalid.push(format!(
                        "{family}: verified-legacy family must carry a {label} source version"
                    ));
                }
            }
            VerificationStatus::VerifiedRenderer => {
                if verification
                    .evidence
                    .as_deref()
                    .is_none_or(|value| value.trim().is_empty())
                {
                    report
                        .invalid
                        .push(format!("{family}: verified-renderer requires evidence"));
                }
            }
            VerificationStatus::VerifiedNoGeometry => {}
            VerificationStatus::ExplicitGap => {
                if verification
                    .reason
                    .as_deref()
                    .is_none_or(|value| value.trim().is_empty())
                {
                    report
                        .invalid
                        .push(format!("{family}: explicit-gap requires a reason"));
                }
                report.gaps.push(family.clone());
            }
        }
    }

    for family in version.families.keys() {
        if !report.used.contains(family) {
            report.stale.push(family.clone());
        }
    }

    Ok(report)
}

fn status_name(status: VerificationStatus) -> &'static str {
    match status {
        VerificationStatus::VerifiedMatch => "verified-match",
        VerificationStatus::VerifiedLegacy => "verified-legacy",
        VerificationStatus::VerifiedRenderer => "verified-renderer",
        VerificationStatus::VerifiedNoGeometry => "verified-no-geometry",
        VerificationStatus::ExplicitGap => "explicit-gap",
        VerificationStatus::Unverified => "unverified",
    }
}

fn print_report(label: &str, report: &CheckReport) {
    let counts = report.counts();
    println!(
        "entity version {label}: {} used families, {} verified, {} explicit gaps (budget {})",
        report.used.len(),
        report
            .used
            .len()
            .saturating_sub(report.gaps.len() + report.unverified.len() + report.missing.len()),
        report.gaps.len(),
        report.gap_budget
    );
    println!(
        "  match {}, legacy {}, renderer {}, no-geometry {}, explicit-gap {}, unverified {}",
        counts["verified-match"],
        counts["verified-legacy"],
        counts["verified-renderer"],
        counts["verified-no-geometry"],
        counts["explicit-gap"],
        counts["unverified"]
    );
    for (title, values) in [
        ("missing from matrix", &report.missing),
        ("unverified", &report.unverified),
        ("stale matrix entries", &report.stale),
        ("invalid entries", &report.invalid),
        ("explicit gaps", &report.gaps),
    ] {
        if values.is_empty() {
            continue;
        }
        println!("  {title}:");
        for value in values {
            println!("    {value}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn catalog() -> EntityCatalog {
        let versions = r#"{"schemaVersion":1,"versions":[
            {"label":"1.20.1","dataVersion":3465},
            {"label":"26.2","dataVersion":4903}
        ]}"#;
        let models = r#"{"schemaVersion":1,"families":[
            {"id":"legacy","textureSize":[16,16],"parts":[{"name":"body"}],
             "reviewed":false,"sourceVersion":"1.20.1"},
            {"id":"current","textureSize":[16,16],"parts":[{"name":"body"}],
             "reviewed":false,"sourceVersion":"26.2"}
        ]}"#;
        let entities = r#"{"schemaVersion":1,"entities":[
            {"id":"minecraft:test","versions":{"min":3463,"max":5023},
             "category":"misc","dimensions":{"width":1,"height":1},
             "defaultVariant":"default","variants":[
                {"id":"default","model":{"kind":"parts","family":"legacy","textures":["test"]},
                 "reviewed":false,"sourceVersion":"1.20.1"}]}
        ]}"#;
        EntityCatalog::from_json(versions, &[entities], &[models]).unwrap()
    }

    fn matrix(family: &str, status: &str, extra: &str, budget: usize) -> MatrixFile {
        serde_json::from_str(&format!(
            r#"{{"schemaVersion":1,"versions":[
                {{"label":"1.20.1","dataVersion":3465,"gapBudget":{budget},
                  "families":{{"{family}":{{"status":"{status}"{extra}}}}}}}
            ]}}"#
        ))
        .unwrap()
    }

    #[test]
    fn verified_match_with_layers_passes() {
        let matrix = matrix("legacy", "verified-match", r#","layers":["BODY"]"#, 0);
        let report = evaluate(&catalog(), &matrix, "1.20.1", false).unwrap();
        assert!(report.missing.is_empty());
        assert!(report.unverified.is_empty());
        assert!(report.gaps.is_empty());
    }

    #[test]
    fn missing_and_unverified_families_fail() {
        let empty = matrix("other", "verified-match", r#","layers":["BODY"]"#, 0);
        let report = evaluate(&catalog(), &empty, "1.20.1", false).unwrap();
        assert_eq!(report.missing, ["legacy"]);

        let unverified = matrix("legacy", "unverified", "", 0);
        let report = evaluate(&catalog(), &unverified, "1.20.1", false).unwrap();
        assert_eq!(report.unverified, ["legacy"]);
    }

    #[test]
    fn explicit_gap_respects_the_budget_and_requires_a_reason() {
        let gap = matrix("legacy", "explicit-gap", r#","reason":"not compared""#, 1);
        let report = evaluate(&catalog(), &gap, "1.20.1", false).unwrap();
        assert_eq!(report.gaps, ["legacy"]);
        assert!(report.invalid.is_empty());

        let no_reason = matrix("legacy", "explicit-gap", "", 1);
        let report = evaluate(&catalog(), &no_reason, "1.20.1", false).unwrap();
        assert!(!report.invalid.is_empty());
    }

    #[test]
    fn verified_legacy_requires_the_label_and_layers() {
        let good = matrix("legacy", "verified-legacy", r#","layers":["BODY"]"#, 0);
        let report = evaluate(&catalog(), &good, "1.20.1", false).unwrap();
        assert!(report.invalid.is_empty());

        let no_layers = matrix("legacy", "verified-legacy", "", 0);
        let report = evaluate(&catalog(), &no_layers, "1.20.1", false).unwrap();
        assert!(!report.invalid.is_empty());
    }

    #[test]
    fn stale_entries_are_reported() {
        let stale = matrix("legacy", "verified-match", r#","layers":["BODY"]"#, 0);
        let mut stale = stale;
        stale.versions[0].families.insert(
            "unused".to_string(),
            FamilyVerification {
                status: VerificationStatus::VerifiedNoGeometry,
                layers: Vec::new(),
                reason: Some("unused".to_string()),
                evidence: None,
            },
        );
        let report = evaluate(&catalog(), &stale, "1.20.1", false).unwrap();
        assert_eq!(report.stale, ["unused"]);
    }

    #[test]
    fn builtin_matrix_matches_the_builtin_catalog() {
        let catalog = EntityCatalog::builtin().unwrap();
        let matrix: MatrixFile = serde_json::from_str(MATRIX_JSON).unwrap();
        let report = evaluate(catalog, &matrix, "1.20.1", false).unwrap();
        assert!(report.missing.is_empty(), "{:?}", report.missing);
        assert!(report.unverified.is_empty(), "{:?}", report.unverified);
        assert!(report.stale.is_empty(), "{:?}", report.stale);
        assert!(report.invalid.is_empty(), "{:?}", report.invalid);
        assert!(
            report.gaps.len() <= report.gap_budget,
            "gap budget exceeded: {} > {}",
            report.gaps.len(),
            report.gap_budget
        );
    }
}

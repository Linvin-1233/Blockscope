use std::io::Write;

use crate::error::{Error, Result};

pub(super) fn write_item_coverage(
    source: blockscope_material::AssetSource,
    data_version: i32,
    require_complete: bool,
    mut output: impl Write,
) -> Result<()> {
    use blockscope_item::ItemCoverageDenominator;

    let handlers = blockscope_item::SpecialItemHandlers::default();
    let scan_source = source
        .fork()
        .map_err(|error| Error::message(error.to_string()))?;
    let (report, denominator) =
        blockscope_item::scan_coverage_with_denominator(scan_source, data_version, handlers)
            .map_err(|error| Error::message(error.to_string()))?;

    writeln!(output, "items: {}", report.total)?;
    writeln!(
        output,
        "denominator: {}",
        match denominator {
            ItemCoverageDenominator::Registry => "same-version item registry",
            ItemCoverageDenominator::ModernDefinitions => {
                "item definitions (no same-version registry; registered coverage unverified)"
            }
            ItemCoverageDenominator::LegacyModels => {
                "legacy model heuristic (no same-version registry; registered coverage unverified)"
            }
        }
    )?;
    writeln!(
        output,
        "generated: {}, cuboid: {}, composite: {}, special: {}, empty: {}, missing: {}",
        report.generated,
        report.cuboid,
        report.composite,
        report.special,
        report.empty,
        report.missing
    )?;
    writeln!(
        output,
        "unsupported: definitions {}, namespaces {}, properties {}, tints {}",
        report.unsupported_definitions,
        report.unsupported_namespaces,
        report.unsupported_properties,
        report.unsupported_tints
    )?;
    writeln!(
        output,
        "missing textures: {}, missing special handlers: {}",
        report.missing_textures, report.missing_special_handlers
    )?;
    for path in &report.missing_texture_paths {
        writeln!(output, "  texture {path}")?;
    }
    for entry in &report.entries {
        if entry.kind == "missing" || entry.missing_handler || entry.missing_texture {
            writeln!(
                output,
                "  {} ({}{}{})",
                entry.id,
                entry.kind,
                entry
                    .special
                    .as_deref()
                    .map(|kind| format!(", {kind}"))
                    .unwrap_or_default(),
                if entry.missing_texture {
                    ", missing texture"
                } else {
                    ""
                }
            )?;
        }
    }
    if !report.special_model_issues.is_empty() {
        write_special_model_issues(&mut output, source, data_version, &report)?;
    }

    if require_complete && !report.is_complete() {
        return Err(Error::message(
            "item model coverage is incomplete; see the gaps above",
        ));
    }
    if require_complete && denominator != ItemCoverageDenominator::Registry {
        return Err(Error::message(
            "complete coverage requires a same-version item registry",
        ));
    }
    Ok(())
}

fn write_special_model_issues(
    output: &mut impl Write,
    source: blockscope_material::AssetSource,
    data_version: i32,
    report: &blockscope_item::ItemCoverage,
) -> Result<()> {
    use blockscope_item::{ItemRenderer, ItemStack};
    use blockscope_nbt::{NbtCompound, NbtValue};

    let total = report.special_model_issues.len();
    writeln!(output, "special model issues: {total}")?;
    // The coverage API only exposes aggregate issues. Prepare the same default
    // stacks again on this path to attribute each issue to its item.
    let mut renderer =
        ItemRenderer::open(source).map_err(|error| Error::message(error.to_string()))?;
    let mut seen = 0;
    for entry in &report.entries {
        let mut tag = NbtCompound::default();
        tag.insert("id".to_string(), NbtValue::String(entry.id.clone()));
        let stack = ItemStack::from_compound(&tag).expect("coverage entry is a valid item");
        renderer.prepare(&stack, data_version);
        let diagnostics = renderer.diagnostics();
        for issue in &diagnostics.special_model_issues[seen..] {
            let (branch, reason) = special_model_issue_summary(issue);
            writeln!(
                output,
                "  {} ({branch}): {reason}",
                entry.id.escape_default()
            )?;
        }
        seen = diagnostics.special_model_issues.len();
    }
    if seen != total {
        writeln!(
            output,
            "  attributed {seen} issues on repeat; expected {total}"
        )?;
    }
    Ok(())
}

fn special_model_issue_summary(issue: &str) -> (&str, &'static str) {
    // Report only known branch labels and static reasons: a renderer error may
    // interpolate a value from a model definition or an item component.
    if issue.starts_with("player_head profile") {
        return (
            "player_head",
            "skin unavailable offline; used a vanilla default",
        );
    }
    let (branch, detail) = issue.split_once(": ").unwrap_or(("", ""));
    if !blockscope_item::is_known_special_kind(branch) {
        return ("unknown renderer", "could not prepare special model");
    }
    let reason = match branch {
        _ if detail.starts_with("renderer is unavailable in data version ") => {
            "renderer unavailable in this data version"
        }
        "bundle/selected_item" => "selection is transient GUI state and is not stored in saves",
        "end_cube" => "requires the vanilla end portal shader, which item geometry cannot express",
        "chest" if detail.starts_with("chest_type: invalid chest half ") => {
            "invalid chest half in model definition"
        }
        _ => "could not prepare special model",
    };
    (branch, reason)
}

#[cfg(test)]
mod item_coverage_tests;

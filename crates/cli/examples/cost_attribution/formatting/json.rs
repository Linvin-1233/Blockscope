#[cfg(feature = "gpu")]
use super::model::ParitySection;
use super::model::{CensusSection, ExecutedConfig, Outcome, SensitivityRow, WaterfallSection};

impl<T> Outcome<T> {
    /// One JSON shape for every section: a status and, only when measured, a
    /// value. A reader never has to guess whether `0` means zero or absence.
    pub(super) fn to_json(&self, body: impl Fn(&T) -> serde_json::Value) -> serde_json::Value {
        match self {
            Self::Measured(value) => serde_json::json!({
                "status": "measured",
                "value": body(value),
            }),
            Self::NotApplicable(reason) => serde_json::json!({
                "status": "not-applicable",
                "reason": reason,
            }),
            Self::Skipped(reason) => serde_json::json!({
                "status": "skipped",
                "reason": reason,
            }),
            Self::NotRun => serde_json::json!({ "status": "not-run" }),
        }
    }
}

impl ExecutedConfig {
    pub(super) fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "scene": self.scene,
            "materialSource": self.material_source,
            "camera": {
                "yaw": self.yaw,
                "elevation": self.elevation,
                "fit": self.camera_fit,
                "width": self.width,
                "height": self.height,
            },
            "coverage": {
                "sampleSpacing": self.sample_spacing,
                "subSamples": self.sub_samples,
                "depthPrecision": self.depth_precision,
            },
            "occluderSet": self.occluder_set,
            "cellBudget": {
                "maxCells": self.max_cells,
                "bytes": self.cell_budget_bytes,
            },
        })
    }
}

impl CensusSection {
    pub(super) fn to_json(&self) -> serde_json::Value {
        let production = match self.production {
            Some(production) => serde_json::json!({
                "pages": production.pages,
                "walls": production.walls,
                "agrees": production.agrees,
            }),
            None => serde_json::json!({ "status": "unavailable" }),
        };
        serde_json::json!({
            "grid": { "min": self.grid_min, "size": self.grid_size },
            "regions": self.regions,
            "quads": self.quads,
            "opaqueQuads": self.opaque_quads,
            "cutoutQuads": self.cutout_quads,
            "translucentQuads": self.translucent_quads,
            "blocksVisited": self.blocks_visited,
            "unknownBlocks": self.unknown_blocks,
            "pages": self.pages,
            "walls": self.walls,
            "wallFraction": self.wall_fraction,
            "opaqueBlocks": self.opaque_blocks,
            "nonAirBlocks": self.non_air_blocks,
            "production": production,
        })
    }
}

pub(super) fn waterfall_to_json(section: &WaterfallSection) -> serde_json::Value {
    serde_json::json!({
        "stages": section
            .fall
            .stages
            .iter()
            .map(|stage| serde_json::json!({
                "stage": stage.label,
                "quadsRemaining": stage.quads_remaining,
                "quadsDropped": stage.quads_dropped,
                "trianglesSaved": stage.triangles_saved,
                "cumulativeMicros": stage.cumulative_micros,
                "incrementalMicros": stage.incremental_micros,
            }))
            .collect::<Vec<_>>(),
        "totalQuads": section.total,
        "submittedQuads": section.submitted,
        "submittedByArea": {
            "belowQuarterPixel": section.fall.submitted_by_area[0],
            "belowOnePixel": section.fall.submitted_by_area[1],
            "atOrAboveOnePixel": section.fall.submitted_by_area[2],
        },
        "submittedByLayer": {
            "opaque": section.fall.submitted_by_layer[0],
            "cutout": section.fall.submitted_by_layer[1],
            "translucent": section.fall.submitted_by_layer[2],
        },
    })
}

pub(super) fn ladder_to_json(rows: &[blockscope_render::LadderRow]) -> serde_json::Value {
    serde_json::json!(
        rows.iter()
            .map(|row| serde_json::json!({
                "granularity": row.granularity.label(),
                "visibleUnits": row.visible_units,
                "submittedQuads": row.submitted_quads,
                "submittedTriangles": row.submitted_triangles,
                "drawCallsCompact": row.draw_calls_compact,
                "drawCallsFallback": row.draw_calls_fallback,
                "stateChangesCompact": row.state_changes_compact,
                "residentBytes": row.resident_bytes,
                "cullingMicros": row.culling_micros,
            }))
            .collect::<Vec<_>>()
    )
}

/// Reporting: one row, with the classification kept as it was decided. A
/// `NotComparable` row stays not comparable: it is never flattened into a pass,
/// a failure, or a not-applicable section.
#[cfg(feature = "gpu")]
fn parity_row_to_json(parity: &blockscope_render::ClassifierParity) -> serde_json::Value {
    use blockscope_render::ParityStatus;
    let (verdict, reason) = match parity.status {
        ParityStatus::Holds => ("holds", None),
        ParityStatus::Violated => ("violated", None),
        ParityStatus::NotComparable(reason) => ("not-comparable", Some(reason)),
    };
    let by_layer = parity.by_layer.map(|layers| {
        layers
            .iter()
            .enumerate()
            .map(|(index, (tp, fp, tn, false_negatives))| {
                let layer = ["opaque", "cutout", "translucent"][index];
                serde_json::json!({
                    "layer": layer,
                    "tp": tp,
                    "fp": fp,
                    "tn": tn,
                    "falseNegatives": false_negatives,
                })
            })
            .collect::<Vec<_>>()
    });
    serde_json::json!({
        "classifier": parity.classifier,
        "positive": parity.positive,
        "rule": parity.rule,
        "decisions": parity.decisions,
        "tp": parity.tp,
        "fp": parity.fp,
        "tn": parity.tn,
        "falseNegatives": parity.false_negatives,
        "rawDifferences": parity.raw_differences,
        "byLayer": by_layer,
        "oneDirectionalOk": parity.one_directional_ok,
        "verdict": verdict,
        "verdictReason": reason,
        "isGate": parity.status.is_gate(),
    })
}

#[cfg(feature = "gpu")]
pub(super) fn parity_to_json(section: &ParitySection) -> serde_json::Value {
    serde_json::json!({
        "rows": {
            "recordClass": parity_row_to_json(&section.record),
            "faceGroup": parity_row_to_json(&section.face),
            "visibility": parity_row_to_json(&section.visibility),
        },
        "reportingPath": {
            "reportCompactQuads": section.report_compact_quads,
            "productionCompactQuads": section.production_compact_quads,
            "usesProduction": section.reporting_uses_production,
        },
        "independentReportingPathProof": section.independent_proof.to_json(|counts| {
            serde_json::json!({
                "reportCompactQuads": counts.report_compact_quads,
                "productionCompactQuads": counts.production_compact_quads,
            })
        }),
        "visibilityZoom": section.visibility_zoom,
        "branchProbes": section
            .probes
            .iter()
            .map(|probe| serde_json::json!({
                "block": probe.block,
                "opaque": probe.opaque,
                "expectedOpaque": probe.expected_opaque,
                "layer": probe.layer,
                "expectedLayer": probe.expected_layer,
                "fluid": probe.fluid,
                "quads": probe.quads,
                "layers": probe.layers,
                "ok": probe.ok,
            }))
            .collect::<Vec<_>>(),
    })
}

#[cfg(not(feature = "gpu"))]
pub(super) fn parity_to_json(_: &()) -> serde_json::Value {
    serde_json::json!({})
}

/// Reporting: a section that is printed but has no structured execution path
/// yet. `not-run` is a different fact from `skipped`: nothing decided to skip
/// these, they simply are not computed into the report value, so a consumer
/// cannot read a number for them and must not read the absence as a zero.
pub(super) fn not_yet_structured() -> serde_json::Value {
    Outcome::<()>::NotRun.to_json(|_| serde_json::json!({}))
}

/// Reporting: apply the output scope. A section `--section` excludes is reported
/// as skipped, exactly as the census is, so a JSON consumer sees the same scope
/// the Markdown prints. This filters presentation only: the waterfall and the
/// ladder stay computed when excluded, because the checks read them.
pub(super) fn scoped<T>(
    wanted: bool,
    outcome: &Outcome<T>,
    body: impl Fn(&T) -> serde_json::Value,
) -> serde_json::Value {
    if wanted {
        outcome.to_json(body)
    } else {
        Outcome::<T>::Skipped("excluded by --section").to_json(body)
    }
}

pub(super) fn sensitivity_to_json(rows: &[SensitivityRow]) -> serde_json::Value {
    serde_json::json!(
        rows.iter()
            .map(|row| serde_json::json!({
                "predicate": row.predicate,
                "counterfactual": row.counterfactual,
                "occluderBlocks": row.occluder_blocks,
                "visibleBlocks": row.visible_blocks,
                "occlusionDropped": row.occlusion_dropped,
                "submittedQuads": row.submitted,
                "conserved": row.conserved,
            }))
            .collect::<Vec<_>>()
    )
}

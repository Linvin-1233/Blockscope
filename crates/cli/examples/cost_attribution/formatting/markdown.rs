use blockscope_render::Granularity;

use super::config::{TRIANGLES_PER_SECOND, WORKING_SET_BYTES};
use super::model::{CensusSection, Checks, SensitivityRow, WaterfallSection};

/// The attribution rule's measured deviation, recorded rather than hidden.
///
/// These numbers were measured on `000001` at yaw 45 / elevation 30 by
/// `attribution_audit`, which compares attribution against the mesher's own
/// `BlockInstance` quad ranges. They are a measurement for that fixture and
/// camera, not a general bound; another scene needs the audit re-run.
pub(super) fn print_attribution_deviation() {
    println!("## Known attribution deviation");
    println!("A quad is attributed to floor(centroid - 0.5 * normal) plus the page");
    println!("origin. For an inward-facing quad on an interior block boundary that");
    println!("lands on the neighbouring block. Measured on 000001 at this camera:");
    println!("- 3,401,011 of 79,025,645 covered quads attributed to a neighbour (4.30%)");
    println!("- every one of them one axis by one block; none involved clamping");
    println!("- 58,396 of them cross a visibility boundary");
    println!("- submitted quads move by -5,916 of 3,615,968, which is -0.164%");
    println!("The direction is conservative: the report understates the submitted work.");
    println!("Re-measure with `attribution_audit` for another scene.");
    println!();
}

pub(super) fn print_rules() {
    println!("## Rules");
    println!("Every number below is derived by one rule, stated here.");
    println!("- Submitted quads: quads in face groups that are non-empty and pass");
    println!("  face_visible, which is what residency::draw_frame counts as");
    println!("  visible_quads. Mirrors instance::face_visible and instance::face_group.");
    println!("- Submitted triangles: twice the submitted quads.");
    println!("- Draw calls (compact): one per kept unit per non-empty visible group,");
    println!("  over the six groups draw_compact_pages walks.");
    println!("- Draw calls (fallback): the same over the seven groups");
    println!("  draw_instance_batches walks.");
    println!("- State changes (compact): kept units with a compact draw, plus the");
    println!("  compact draws, plus the frame's one vertex-buffer bind.");
    println!("- Resident bytes: 32 per compact-eligible quad plus 92 per fallback");
    println!("  quad, the two strides in residency.rs. This is record occupancy, not the");
    println!("  arena's charge: the size-class rounding the arena applies is reported per");
    println!("  page below and is larger.");
    println!("- Projected-area buckets: a second streaming pass, because screen area");
    println!("  depends on the camera. Quad counts still come from the first pass.");
    println!("- Granularity rungs all read the same Cell table, so they cannot");
    println!("  disagree about how many quads exist.");
    println!("- The depth distribution is camera-space, `(p - c) . f`; the world-axis");
    println!("  histogram is reported separately and is not a visibility measurement.");
    println!("- Per-page percentiles are over pages with at least one drawn block.");
    println!("- Pyramid levels are real coarse Scenes meshed by the production mesher.");
    println!("  The occluder rule is all-children-opaque and is independent of the visual");
    println!("  rule; projected pixels are an AABB estimate, not visible coverage.");
    println!("- Memory keeps three currencies apart: container logical capacity, process");
    println!("  memory (current and peak separately), and the cell allocation budget.");
    println!();
}

/// Reporting: render the section it is given. It holds no grid, no scene and no
/// statistics, so it cannot re-derive the census or the agreement verdict.
pub(super) fn print_census(section: &CensusSection) {
    println!("## Census");
    println!(
        "grid {}x{}x{} at {:?}",
        section.grid_size[0], section.grid_size[1], section.grid_size[2], section.grid_min
    );
    println!("regions {}", section.regions);
    println!(
        "quads {} (opaque {}, cutout {}, translucent {})",
        section.quads, section.opaque_quads, section.cutout_quads, section.translucent_quads
    );
    println!("blocks visited {}", section.blocks_visited);
    println!("unknown blocks {}", section.unknown_blocks);
    println!();
    println!("### wallPages");
    println!("Definition, so the number can be checked rather than assumed:");
    println!("- page: 16 x 16 x 16 blocks, the residency page and the PageGraph key;");
    println!("- face closed: all 256 blocks on that face are opaque full cubes; any");
    println!("  other block, air included, opens it;");
    println!("- wall page: all six faces closed;");
    println!("- denominator: pages holding at least one non-air block, the same");
    println!("  denominator PageGraph::wall_summary uses.");
    println!();
    println!(
        "diagnostic census: {} of {} pages closed on all six faces ({:.4}%)",
        section.walls,
        section.pages,
        100.0 * section.wall_fraction
    );
    println!(
        "opaque blocks {} of {} non-air blocks",
        section.opaque_blocks, section.non_air_blocks
    );
    match section.production {
        Some(production) => {
            println!(
                "production PageGraph::wall_summary: {} of {} pages ({})",
                production.walls,
                production.pages,
                if production.agrees {
                    "agrees with the diagnostic census"
                } else {
                    "DIVERGES from the diagnostic census"
                }
            );
            if !production.agrees {
                println!("  A divergence is reported rather than reconciled: the two");
                println!("  definitions differ, so neither number replaces the other.");
            }
        }
        None => println!("production comparison: unavailable (built without the gpu feature)"),
    }
    println!();
}

/// Reporting: render rows it is given. It cannot recompute, because it holds no
/// grid, no scene and no camera.
pub(super) fn print_sensitivity(
    rows: &[SensitivityRow],
    blocks_visited: u64,
    ladder_rows: &[blockscope_render::LadderRow],
) {
    println!("## Occluder predicate sensitivity");
    println!("These are counterfactual predicate-sensitivity measurements, not claims");
    println!("that all three predicates are valid production occlusion policies. A cutout");
    println!("block has alpha holes and a translucent block is see-through, so the last two");
    println!("can hide geometry a viewer can see. They measure what the conservative");
    println!("predicate gives up; they are not optimisation advice.");
    println!();
    println!("Everything except the occluder set is held fixed: the same scene, mesh,");
    println!("camera, viewport, grid attribution and block granularity.");
    println!();

    let baseline = rows.first().map(|row| row.submitted).unwrap_or(0);
    println!(
        "{:<28} {:>14} {:>12} {:>14} {:>14} {:>10} {:>9}",
        "occluder set",
        "occluder blks",
        "share",
        "visible blks",
        "occlusion drop",
        "submitted",
        "d-sub"
    );
    for row in rows {
        let share = if blocks_visited == 0 {
            0.0
        } else {
            100.0 * row.occluder_blocks as f64 / blocks_visited as f64
        };
        let delta = row.submitted as i64 - baseline as i64;
        println!(
            "{:<28} {:>14} {:>11.2}% {:>14} {:>14} {:>10} {:>+9}",
            format!(
                "{}{}",
                row.predicate,
                if row.counterfactual {
                    " (counterfactual)"
                } else {
                    " (production)"
                }
            ),
            row.occluder_blocks,
            share,
            row.visible_blocks,
            row.occlusion_dropped,
            row.submitted,
            delta
        );
    }
    println!();
    println!("occluder pages: the wallPage census does not depend on the occluder set,");
    println!("because its definition is fixed to opaque full cubes. Reported once in the");
    println!("census section, not repeated per row.");
    println!(
        "conservation per row: {}",
        if rows.iter().all(|row| row.conserved) {
            "ok, dropped plus submitted equals the quad total under every predicate"
        } else {
            "FAIL"
        }
    );
    // The production row must reproduce the ladder's block rung, which is the
    // same computation over the same table and camera. If it does not, one of
    // the two sections used a different scene, camera or attribution.
    if let (Some(first), Some(block_row)) = (
        rows.first(),
        ladder_rows
            .iter()
            .find(|row| row.granularity == Granularity::Block),
    ) {
        let agrees = block_row.visible_units == first.visible_blocks
            && block_row.submitted_quads == first.submitted;
        println!(
            "production row versus the ladder's block rung: {} ({} / {} against {} / {})",
            if agrees { "agrees" } else { "DIVERGES" },
            first.visible_blocks,
            first.submitted,
            block_row.visible_units,
            block_row.submitted_quads
        );
    }
    println!();
}

/// Reporting: render the section it is given. It reads the two figures the
/// execution resolved rather than deriving them, and it holds no grid.
pub(super) fn print_waterfall(section: &WaterfallSection) {
    println!("## Drop-reason waterfall (block granularity)");
    println!(
        "{:<12} {:>14} {:>14} {:>14} {:>12} {:>12}",
        "stage", "remaining", "dropped", "tris saved", "cum us", "incr us"
    );
    for stage in &section.fall.stages {
        println!(
            "{:<12} {:>14} {:>14} {:>14} {:>12} {:>12}",
            stage.label,
            stage.quads_remaining,
            stage.quads_dropped,
            stage.triangles_saved,
            stage.cumulative_micros,
            stage.incremental_micros
        );
    }
    let total = section.total;
    let submitted = section.submitted;
    println!(
        "submitted {} of {} ({:.2}%)",
        submitted,
        total,
        if total == 0 {
            0.0
        } else {
            100.0 * submitted as f64 / total as f64
        }
    );
    println!(
        "visible-block quads by projected area (before the backface drop): <0.25px {}  <1px {}  >=1px {}",
        section.fall.submitted_by_area[0],
        section.fall.submitted_by_area[1],
        section.fall.submitted_by_area[2]
    );
    println!(
        "visible-block quads by layer (before the backface drop): opaque {} cutout {} translucent {}",
        section.fall.submitted_by_layer[0],
        section.fall.submitted_by_layer[1],
        section.fall.submitted_by_layer[2]
    );
    println!();
}

pub(super) fn print_ladder(rows: &[blockscope_render::LadderRow]) {
    println!("## Granularity ladder");
    println!(
        "{:<18} {:>10} {:>14} {:>14} {:>12} {:>12} {:>12} {:>14} {:>10} {:>10}",
        "granularity",
        "units",
        "sub quads",
        "sub tris",
        "draws cmp",
        "draws fb",
        "state chg",
        "occupancy B",
        "fits",
        "pred ms"
    );
    for row in rows {
        let predicted = row.submitted_triangles as f64 / TRIANGLES_PER_SECOND * 1000.0;
        println!(
            "{:<18} {:>10} {:>14} {:>14} {:>12} {:>12} {:>12} {:>14} {:>10} {:>10.1}",
            row.granularity.label(),
            row.visible_units,
            row.submitted_quads,
            row.submitted_triangles,
            row.draw_calls_compact,
            row.draw_calls_fallback,
            row.state_changes_compact,
            row.resident_bytes,
            if row.resident_bytes <= WORKING_SET_BYTES {
                "yes"
            } else {
                "no"
            },
            predicted
        );
    }
    println!();
}

/// Reporting: render verdicts it was given. Its only parameter is the structured
/// result, and nothing reachable from that value owns or borrows a grid, a
/// scene, a camera, a mesh or an attribution input, so it cannot recompute a
/// check it prints.
pub(super) fn print_checks(checks: &Checks) {
    println!("## Conservation and consistency");
    for row in &checks.rows {
        report(row.label, row.ok, &row.detail);
    }
}

fn report(label: &str, ok: bool, detail: &str) {
    println!("{} {label}: {detail}", if ok { "ok  " } else { "FAIL" });
}

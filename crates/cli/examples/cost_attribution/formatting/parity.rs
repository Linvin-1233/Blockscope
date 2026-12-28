#[cfg(feature = "gpu")]
use super::model::ParitySection;

/// Production parity: how far the diagnostic's own decisions can be trusted.
///
/// TP / FP / TN / FN, the raw decision difference, the per-layer split and the
/// one-directional rule are all printed. A bare accuracy is not: with classes
/// this imbalanced it would look good while hiding the false positives that
/// matter.
/// Reporting: render the section it is given. It holds no grid, no scene, no
/// camera and no render options, so it cannot run a comparison, build a zoom
/// camera or re-derive the reporting-path cross-check.
#[cfg(feature = "gpu")]
pub(super) fn print_parity(section: &ParitySection) {
    println!("## Production parity");
    println!("Each classifier is compared decision by decision against production.");
    println!("Positive means the diagnostic's target decision, not a universal");
    println!("\"visible\": a false positive is always the diagnostic being more");
    println!("optimistic than production, which is the direction that costs accuracy.");
    println!();

    print_parity_row(&section.record);
    println!("The row above audits the diagnostic's own approximation as an independent");
    println!("classifier. That is a different question from which implementation produced");
    println!("the byte rows in this report:");
    println!(
        "  report byte rows were built by: {}",
        if section.reporting_uses_production {
            "production compact::qualify"
        } else {
            "the approximation"
        }
    );
    println!("  count-level cross-check, NOT a per-quad identity proof: the compact-quad count");
    println!(
        "  the report used is {} and production's compact count is {} -> {}",
        section.report_compact_quads,
        section.production_compact_quads,
        if section.reporting_uses_production {
            "consistent with the same implementation"
        } else {
            "INCONSISTENT, the paths differ"
        }
    );
    println!("  Equal counts would not catch two different quad sets of equal size, so this");
    println!("  checks the reporting path rather than proving the two are identical.");
    if section.reporting_uses_production {
        println!("  With GPU enabled, record-class reporting delegates to the production");
        println!("  compact::qualify implementation. The independent approximation audit");
        println!("  still reports {} false positives.", section.record.fp);
        println!("  An independent parity proof for the reporting path is not applicable:");
        println!("  it is the same code, so a comparison would be against itself.");
    } else {
        println!("  WARNING: the report used the approximation, so its byte rows inherit");
        println!("  the {} false positives above.", section.record.fp);
    }
    println!();

    print_parity_row(&section.face);

    println!(
        "visibility is compared at zoom {}: on the auto-fit report camera",
        section.visibility_zoom
    );
    println!("production's graph keeps every frustum page, which would make the");
    println!("comparison vacuous.");
    print_parity_row(&section.visibility);
    println!("Production page visibility and diagnostic block visibility operate at");
    println!("different granularities. Their decisions are not expected to form a subset");
    println!("relationship. The reported confusion matrix describes observed disagreement,");
    println!("not classifier correctness.");
    println!("This is not evidence that the diagnostic is more accurate than production's");
    println!("graph. It says only that the two ask different questions, so the row is");
    println!("reported and not used as a parity gate.");
    println!();

    println!("### Classifier branches");
    println!("A synthetic scene proves behaviour, not just input coverage: each block");
    println!("is classified and meshed alone, and the layer its quads land in is checked.");
    println!();
    println!(
        "{:<24} {:>8} {:>8} {:>10} {:>10} {:>8} {:>7}",
        "block", "occlude", "expect", "layer", "expect", "quads", "ok"
    );
    for probe in &section.probes {
        println!(
            "{:<24} {:>8} {:>8} {:>10} {:>10} {:>8} {:>7}",
            probe.block,
            probe.opaque,
            probe.expected_opaque,
            probe.layer,
            probe.expected_layer,
            probe.quads,
            if probe.ok { "ok" } else { "FAIL" }
        );
    }
    println!();
}

#[cfg(feature = "gpu")]
fn print_parity_row(parity: &blockscope_render::ClassifierParity) {
    use blockscope_render::ParityStatus;
    println!("{} — positive: {}", parity.classifier, parity.positive);
    match parity.status {
        ParityStatus::Holds => println!("  rule: {} -> {}", parity.rule, parity.status.label()),
        ParityStatus::Violated => println!(
            "  rule: {} -> {} (comparable, and the rule failed on this data)",
            parity.rule,
            parity.status.label()
        ),
        ParityStatus::NotComparable(reason) => {
            println!("  rule: {} -> {reason}", parity.rule);
            println!("  this row is not a parity gate");
        }
    }
    println!("  decisions {}", parity.decisions);
    println!(
        "  TP {}  FP {}  TN {}  FN {}  raw differences {}",
        parity.tp, parity.fp, parity.tn, parity.false_negatives, parity.raw_differences
    );
    if let Some(by_layer) = parity.by_layer {
        for (index, name) in ["opaque", "cutout", "translucent"].iter().enumerate() {
            let (tp, fp, tn, fneg) = by_layer[index];
            println!("  {name:<12} TP {tp:>10}  FP {fp:>8}  TN {tn:>10}  FN {fneg:>8}");
        }
    }
    println!();
}

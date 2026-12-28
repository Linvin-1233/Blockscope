pub(super) fn print_memory(memory: &blockscope_render::MemoryReport) {
    println!("## Memory");
    println!("Three currencies, kept apart and never added together:");
    println!("- container logical capacity: capacity() x size_of, not resident memory;");
    println!("- process memory: what the OS reports. Current and peak are different, and");
    println!("  the peak is a high-water mark for the whole process since it started, not");
    println!("  the allocation of any one stage;");
    println!("- the cell allocation budget: the --max-cells cap times 24 bytes. It bounds");
    println!("  the Cell array and nothing else.");
    println!();
    println!(
        "cell allocation budget: {} cells x {} B = {} B ({} MiB), Cell array only",
        memory.max_cells,
        blockscope_render::CELL_BYTES,
        memory.cell_budget_bytes,
        memory.cell_budget_bytes / (1024 * 1024)
    );
    println!();
    println!(
        "{:<20} {:>8} {:>14} {:>14} {:>14} {:>16} {:>16}",
        "checkpoint", "ms", "cells", "coverage", "visibility", "proc current", "proc peak"
    );
    for point in &memory.checkpoints {
        let cell = |value: Option<u64>| match value {
            Some(bytes) => format!("{bytes}"),
            None => "unavailable".to_string(),
        };
        println!(
            "{:<20} {:>8} {:>14} {:>14} {:>14} {:>16} {:>16}",
            point.name,
            point.elapsed_ms,
            point.diagnostic.cells,
            point.diagnostic.coverage,
            point.diagnostic.visibility,
            cell(point.process.current_bytes),
            cell(point.process.peak_bytes),
        );
    }
    println!();
    if let Some(last) = memory.checkpoints.last() {
        println!(
            "diagnostic-owned logical capacity at the last checkpoint: {} B",
            last.diagnostic.total()
        );
        println!(
            "process memory source: {} ({})",
            last.process.source,
            last.process.availability.label()
        );
        match last.process.private_bytes {
            Some(bytes) => println!("process private bytes: {bytes}"),
            None => println!("process private bytes: unavailable"),
        }
        match memory.peak_to_diagnostic_ratio() {
            Some(ratio) => println!("process peak / diagnostic logical capacity: {ratio:.2}x"),
            None => println!("process peak / diagnostic logical capacity: unavailable"),
        }
    }
    println!();
    println!("The parsed scene, the material snapshot, and decoded textures are part of");
    println!("process memory but are not owned by the diagnostic, so they appear in the");
    println!("process columns and in neither diagnostic column.");
    println!("The streaming mesh chunk is transient: it is dropped as pages are consumed");
    println!("and is not retained, so it is absent from every column rather than guessed.");
    println!("A peak change between two checkpoints is not an allocation made by that");
    println!("stage; only the checkpoint columns are.");
    println!();
}

pub(super) fn print_records(report: &blockscope_render::RecordReport, label: &str) {
    println!("## Record classes and bytes");
    println!("classifier: {label}");
    println!("This section answers record class, storage representation, and byte");
    println!("cost on their own terms. It is not a memory amplification figure and it");
    println!("does not reinterpret the ladder's submitted-quad ratios, which are");
    println!("geometric counts.");
    println!();
    println!(
        "{:<12} {:>14} {:>14} {:>14} {:>14}",
        "layer", "compact quads", "fallback quads", "compact B", "fallback B"
    );
    for (index, name) in ["opaque", "cutout", "translucent"].iter().enumerate() {
        let (compact, fallback) = report.by_layer[index];
        println!(
            "{:<12} {:>14} {:>14} {:>14} {:>14}",
            name,
            compact,
            fallback,
            blockscope_render::COMPACT_BYTES * compact,
            blockscope_render::FALLBACK_BYTES * fallback
        );
    }
    println!(
        "{:<12} {:>14} {:>14} {:>14} {:>14}",
        "total",
        report.compact_quads,
        report.fallback_quads,
        blockscope_render::COMPACT_BYTES * report.compact_quads,
        blockscope_render::FALLBACK_BYTES * report.fallback_quads
    );
    println!();
    println!(
        "scene bytes {} (32 per compact-eligible quad plus 92 per fallback quad)",
        report.scene_bytes
    );
    println!(
        "arena fallback quads (opaque plus cutout) {}",
        report.arena_fallback_quads()
    );
    println!(
        "translucent fallback quads (the WBOIT arena, not the opaque one) {}",
        report.translucent_fallback_quads()
    );
    println!();
    println!("submitted quads {} (exact)", report.submitted_quads);
    println!(
        "submitted bytes bracket [{}, {}]",
        report.submitted_bytes_low, report.submitted_bytes_high
    );
    println!("The bracket is not a range of error: Cell carries face groups and record");
    println!("classes as orthogonal counters, so a submitted quad's class cannot be");
    println!("recovered from its face group. The low end is every submitted quad compact");
    println!("and the high end is every submitted quad fallback; the exact figure would");
    println!("need a per-class-per-group counter the 24-byte layout does not hold.");
    println!();
}

pub(super) fn print_pyramids(pyramids: &[blockscope_render::Pyramid]) {
    println!("## Coarse pyramid");
    println!("Each level is a real coarse Scene meshed by the production mesher, not a");
    println!("scaled copy of the source mesh. The three visual rules are independent");
    println!("strategies; this table does not assume one wins, and the name of a rule is");
    println!("not evidence for it.");
    println!();
    println!("Occluder fraction: numerator = cells where EVERY child exists, is known to");
    println!("the catalogue, and is an opaque full cube; denominator = every cell of the");
    println!("coarse grid. A cell a visual rule rendered as an opaque material is not");
    println!("thereby an occluder.");
    println!();
    println!("Projected pixels: an AABB ESTIMATE, the screen-space bounding box of a");
    println!("cell's eight projected corners, averaged and maximised over cells whose box");
    println!("touches the viewport. The camera is orthographic, so no cell is clipped by a");
    println!("near plane. This is not measured visible coverage.");
    println!();
    println!(
        "{:<16} {:>3} {:>14} {:>14} {:>12} {:>10} {:>10} {:>12} {:>12}",
        "rule", "lvl", "cells", "quads", "occluders", "occ %", "mixed %", "px mean", "px max"
    );
    for pyramid in pyramids {
        for level in &pyramid.levels {
            let occluder_percent = if level.total_cells == 0 {
                0.0
            } else {
                100.0 * level.occluder_cells as f64 / level.total_cells as f64
            };
            let mixed_percent = if level.total_cells == 0 {
                0.0
            } else {
                100.0 * level.mixed_cells as f64 / level.total_cells as f64
            };
            println!(
                "{:<16} {:>3} {:>14} {:>14} {:>12} {:>9.2}% {:>9.2}% {:>12.1} {:>12.1}",
                pyramid.rule.label(),
                level.cell_blocks,
                level.total_cells,
                level.statistics.quads,
                level.occluder_cells,
                occluder_percent,
                mixed_percent,
                level.projected_pixels_mean,
                level.projected_pixels_max,
            );
        }
    }
    println!();
}

pub(super) fn print_depth(
    distribution: &blockscope_render::DepthDistribution,
    world: &blockscope_render::DepthDistribution,
) {
    println!("## Depth distribution (camera space)");
    println!("Camera-space depth is `(p - c) . f`, the mean over each block's eight");
    println!("corners, from the nearest block to the farthest. This is the axis the");
    println!("camera actually sees along; world X is not that axis at yaw 45.");
    println!("Three sequences, each answering a different question:");
    println!("- attributed: every quad placed in the bin, which is where the geometry sits");
    println!("- visible: quads in drawn blocks, which is what survives viewport and occlusion");
    println!("- submitted: quads in non-empty face groups passing face_visible");
    println!();
    print_depth_bins(distribution);

    let axis = ["x", "y", "z"][world.axis];
    println!("## World-axis distribution (scene histogram, not visibility)");
    println!("World {axis} coordinates. Kept for comparison; it answers where the");
    println!("geometry sits along a world axis, not how far it reaches along the view.");
    println!();
    print_depth_bins(world);
}

fn print_depth_bins(distribution: &blockscope_render::DepthDistribution) {
    println!(
        "{:<24} {:>14} {:>14} {:>14}",
        "range", "attributed", "visible", "submitted"
    );
    for bin in &distribution.bins {
        println!(
            "{:<24} {:>14} {:>14} {:>14}",
            format!("[{:.2}, {:.2})", bin.lo, bin.hi),
            bin.attributed,
            bin.visible,
            bin.submitted
        );
    }
    let (attributed, visible, submitted) = distribution.totals();
    println!(
        "{:<24} {:>14} {:>14} {:>14}",
        "total", attributed, visible, submitted
    );
    println!();
}

pub(super) fn print_waste(waste: &blockscope_render::PageWaste) {
    println!("## Per-page waste");
    println!("Three independent quantities, never one waste rate:");
    println!("- allocation capacity: bytes the arena charges, size-class rounding included");
    println!("- actual occupancy: record bytes, 32 per compact and 92 per fallback quad");
    println!("- unsubmitted quads: what culling removes. Counted in quads because Cell");
    println!("  carries face groups and record classes as orthogonal counters, so a");
    println!("  byte figure would have to assume a split.");
    println!();
    println!("pages {}  drawn pages {}", waste.pages, waste.drawn_pages);
    println!(
        "Population of the percentiles: pages with at least one drawn block ({} of {}).",
        waste.drawn_pages, waste.pages
    );
    println!("Pages with no drawn block count as pages but are excluded from the");
    println!("drawn-fraction and per-drawn-block percentiles. The sparse count uses");
    println!("every page's own block count, so a boundary page is not measured against");
    println!("a nominal 4096.");
    println!(
        "sparse pages (under 1% drawn) {} submitting {} quads",
        waste.sparse_pages, waste.sparse_pages_submitted
    );
    println!(
        "oversize pages (no size class fits) {}",
        waste.oversize_pages
    );
    println!();
    println!(
        "{:<24} {:>14} {:>14} {:>14} {:>14} {:>16}",
        "quantity", "p10", "p50", "p90", "max", "total"
    );
    spread_row("capacity bytes", &waste.capacity);
    spread_row("occupancy bytes", &waste.occupancy);
    spread_row("unsubmitted quads", &waste.unsubmitted_quads);
    spread_row("drawn fraction ppm", &waste.drawn_fraction_ppm);
    spread_row("submitted/drawn block", &waste.submitted_per_drawn_block);
    println!(
        "rounding slack (capacity minus occupancy) {} bytes",
        waste.rounding_slack
    );
    println!("The slack is what fixed size classes cost on this page mix. It is not");
    println!("reclaimable physical memory and not a GPU saving: reducing it needs a");
    println!("different allocator or smaller record classes, not a different camera.");
    println!();
}

fn spread_row(label: &str, spread: &blockscope_render::Spread) {
    println!(
        "{:<24} {:>14} {:>14} {:>14} {:>14} {:>16}",
        label, spread.p10, spread.p50, spread.p90, spread.max, spread.total
    );
}

# Scene-aware offline PNG selection candidate

## Scope

`render --auto-policy cost` reports the execution plan and can select CPU bands to fit a pixel budget. It also shows a historical CPU/DDA comparison for a narrow family of scenes. The default remains `existing`. Only `--backend dda` runs DDA.

The candidate preserves requested output size, sampling, camera, assets, and retained NBT. Malformed input keeps its decoding error. Retained entities, block entities, external assets, modified mesh settings, and out-of-calibration scenes exclude DDA timing advice. Legacy signs containing only Text2, Text3, or Text4 retain their glyph preparation and complete-mesh path.

## Calibration

The original [cost policy](https://github.com/Linvin-1233/Blockscope/pull/43) checked the processor brand to avoid extrapolating one machine's timings to others. A matching brand does not establish equivalent performance or even the same renderer revision. Do not query the processor or treat these numbers as local calibration. The [separate local validation](existing-auto-validation-results.md) does not establish a portable switch threshold either.

For the historical `thin-slab-v1` model, P is the number of internal samples in millions. The fit gives CPU time as 1446.8821 + 21.2515P milliseconds and DDA time as 980.0863 + 296.3152P milliseconds. Its reference recommendation favors DDA only for a predicted saving of at least ten percent.

The calibration uses a single region two blocks high, horizontal dimensions near 2050 by 2562, non-air count near its footprint, and one through fifty used non-air states. Dimensions and blocks per column allow a ten-percent neighborhood, which remains experimental extrapolation.

The contributor reported Windows x86-64, Intel Core i5-13490F and a CPU-only release build in [4846feb](https://github.com/Linvin-1233/Blockscope/commit/4846feb). These describe the original experiment, not requirements for displaying its results. The comparison still requires four threads, supersampling one, square 128 through 2048 pixel output, yaw 45 degrees, elevation 30 degrees, default fit, transparent background, simple-ao-v1, and built-in nearest-filter colors.

## Pixel-buffer budget

The optional --pixel-budget-mib argument budgets raster pixel buffers. Full-frame reservation is 28WHS^2 bytes. If it exceeds the budget, the candidate chooses the largest band height allowed by a conservative W(28S^2+4) bytes per output row.

A budget that cannot reserve one row returns OUTPUT_TOO_LARGE before replacing the target. Scene storage, meshes, textures, encoder scratch, total process peak, and temporary disk are outside this budget. Successful output uses the existing atomic band-writing path.

## Diagnostics and acceptance

A successful cost-policy render emits one `auto-decision` record on stderr. In diagnostic schema 2, the top-level `recommendation` follows `executed`. Only `dda.reference` can contain the historical timings and comparison. A matching workload reports `reference-only`; other workloads retain their exclusion reason and a null reference. The same workload must produce the same reference comparison across hosts and builds. GPU selection, band height, PNG bytes, and stdout must not depend on that comparison.

Acceptance includes unchanged PNGs and logical statistics for applicable CPU cases, modern and legacy sign glyphs, explicit-option guards, target preservation on impossible budgets, and reported rather than hidden DDA fidelity differences. Broader machine, camera, GPU, disk, and total-memory calibration remains future work.

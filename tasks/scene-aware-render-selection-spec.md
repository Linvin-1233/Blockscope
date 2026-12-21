# Scene-aware offline PNG selection candidate

## Scope

The opt-in render --auto-policy cost candidate estimates CPU and DDA costs within a narrow calibrated scene family. The default policy remains existing. Explicit backends and incompatible options retain their validation behavior. DDA remains an explicit user action even when recommended.

The candidate preserves requested output size, sampling, camera, assets, and retained NBT. Malformed input keeps its decoding error. Retained entities, block entities, external assets, modified mesh settings, and out-of-calibration scenes exclude DDA timing advice. Legacy signs containing only Text2, Text3, or Text4 retain their glyph preparation and complete-mesh path.

## Calibration

The thin-slab-v1 model uses millions of internal samples P. Estimated CPU elapsed time is 1446.8821 + 21.2515P milliseconds. Estimated DDA elapsed time is 980.0863 + 296.3152P milliseconds. DDA advice requires a predicted saving of at least ten percent.

The calibration uses a single region two blocks high, horizontal dimensions near 2050 by 2562, non-air count near its footprint, and one through fifty used non-air states. Dimensions and blocks per column allow a ten-percent neighborhood, which remains experimental extrapolation.

The measured host is Windows x86-64 with an Intel Core i5-13490F, CPU Release build, four threads, supersampling one, square 128 through 2048 pixel output, yaw 45 degrees, elevation 30 degrees, default fit, transparent background, simple-ao-v1, and built-in nearest-filter colors. A separate synthetic slab checked holdout settings.

## Pixel-buffer budget

The optional --pixel-budget-mib argument budgets raster pixel buffers. Full-frame reservation is 28WHS^2 bytes. If it exceeds the budget, the candidate chooses the largest band height allowed by a conservative W(28S^2+4) bytes per output row.

A budget that cannot reserve one row returns OUTPUT_TOO_LARGE before replacing the target. Scene storage, meshes, textures, encoder scratch, total process peak, and temporary disk are outside this budget. Successful output uses the existing atomic band-writing path.

## Diagnostics and acceptance

A successful render emits one stderr auto-decision JSON record containing the recommendation, executed path, estimates, selected band height, and decision overhead. GPU-capable builds retain the existing adapter, precision, memory, and policy checks where the fallback fits the pixel budget.

Acceptance includes unchanged PNGs and logical statistics for applicable CPU cases, modern and legacy sign glyphs, explicit-option guards, target preservation on impossible budgets, and reported rather than hidden DDA fidelity differences. Broader machine, camera, GPU, disk, and total-memory calibration remains future work.

# Scene-aware offline PNG selection candidate

## Scope

`--auto-policy cost` reports the execution plan and can select CPU bands to fit a pixel budget. The default remains `existing`.

The candidate preserves requested output size, sampling, camera, assets, and retained NBT. Malformed input keeps its decoding error. Legacy signs containing only Text2, Text3, or Text4 retain their glyph preparation and complete-mesh path.

## Pixel-buffer budget

The optional --pixel-budget-mib argument budgets raster pixel buffers. Full-frame reservation is 28WHS^2 bytes. If it exceeds the budget, the candidate chooses the largest band height allowed by a conservative W(28S^2+4) bytes per output row.

A budget that cannot reserve one row returns OUTPUT_TOO_LARGE before replacing the target. Scene storage, meshes, textures, encoder scratch, total process peak, and temporary disk are outside this budget. Successful output uses the existing atomic band-writing path.

## Diagnostics and acceptance

A successful cost-policy render emits one `auto-decision` record on stderr. In diagnostic schema 3, the top-level `recommendation` follows `executed`.

Acceptance includes unchanged PNGs and logical statistics for applicable CPU cases, modern and legacy sign glyphs, explicit-option guards, and target preservation on impossible budgets. Broader machine, camera, GPU, disk, and total-memory calibration remains future work.

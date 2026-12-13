# Reuse DDA model footprints

The renderer detects cell-contained geometry during model validation and skips overhang indexing for that case. Otherwise, it computes each region palette member's footprint once, stores only overhanging entries, and reuses those entries across occupied sections.

Temporary cache capacity is charged to the existing DDA budget. Unused out-of-range palette members retain their previous behavior. An occupied out-of-range model still fails explicitly.

This branch is based on the complete-scene DDA candidate. It does not depend on the CPU sample-grid optimization.

## Local evidence

All 20 PNGs match the complete-scene DDA base byte-for-byte. The sum of per-case medians decreased from 30.182 to 19.037 seconds, about 36.9 percent, with 17 cases faster. The median per-case reduction was about 2.1 percent.

On the dense catalog case, elapsed time decreased from 15.08 to 4.42 seconds. The original model/index preparation interval decreased from 11.23 seconds to about 0.68 seconds. Peak process working set was approximately unchanged. Most memory changes across the paired DDA cases were within about two percent.

The shared complete-scene fidelity and memory limitations remain documented in dda-complete-scene.md. Private evaluation data and generated artifacts are excluded.

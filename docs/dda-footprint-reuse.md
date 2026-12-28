# DDA model-footprint reuse

Status: historical local optimization comparison based on the
[complete-scene DDA candidate](dda-complete-scene.md). The source record does
not identify a measurement date, source revision or host. The optimization did
not depend on CPU sample-grid rejection.

## Indexing and budget behavior

The evaluated renderer detected cell-contained geometry during model validation
and skipped overhang indexing for that case. Otherwise, it computed each region
palette member's footprint once, stored only overhanging entries and reused
those entries across occupied sections.

Temporary cache capacity counted toward the existing DDA budget. Unused
out-of-range palette members retained their previous behavior; an occupied
out-of-range model still failed explicitly.

## Local evidence

All 20 PNGs matched the complete-scene DDA base byte-for-byte. The sum of
per-case medians decreased from 30.182 to 19.037 seconds, about 36.9 percent,
with 17 cases faster. The median per-case reduction was about 2.1 percent.
The sum describes this corpus rather than a representative per-render speedup.

On the dense catalog case, elapsed time decreased from 15.08 to 4.42 seconds.
The original model/index preparation interval decreased from 11.23 seconds to
about 0.68 seconds. Peak process working set was approximately unchanged. Most
memory changes across the paired DDA cases were within about two percent.

The image comparison established equivalence to the evaluated DDA base, not
to the CPU reference. The complete-scene candidate's fidelity and memory
limitations therefore still applied. Private evaluation data and generated
artifacts are not distributed with this report.

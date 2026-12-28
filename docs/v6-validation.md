# V6 integrated renderer

V6 was an integration build of Blockscope 0.5.2. It combined the shared banded PNG
and DDA renderer (#44), retained entity rendering (#41), CPU sample culling (#40),
palette footprint reuse (#42) and optional cost selection (#43). The PR numbers
refer to [the upstream project](https://github.com/Linvin-1233/Blockscope/pulls).
The measurements below describe that build and its local validation inputs, not
a performance guarantee for later builds.

## Renderer selection

```sh
blockscope render model.litematic --backend cpu --output reference.png
blockscope render model.litematic --auto-policy cost --pixel-budget-mib 4 --output limited.png
blockscope render model.litematic --backend dda --output experimental.png
```

The first command selects the CPU reference path. The second can select CPU bands under
a pixel-buffer budget. The budget excludes scene, geometry, texture, encoder and
temporary file storage. The third explicitly requests experimental DDA.
The V6 estimates used an earlier thin-slab fit. Current builds report that fit
under `dda.reference` only. It does not predict local timings or select DDA.

## Plane-depth correction and validation

The validated correction detected legacy sign text on any of the four lines
before selecting streaming; cost selection and the service guard used the same
decision. CPU and DDA evaluated axis-aligned face depth against a shared plane,
while sloped surfaces retained interpolation. Compact CPU record and spill-file
sizes did not change.

On the 20-input 128 × 128 corpus, the CPU/DDA differences fell from 301 to
18 pixels. A replay using the original projected triangles reproduced each
pixel on both paths. All 283 differences at coincident surfaces disappeared.
The remaining 18 are due to average versus per-sample depth ordering. No new
locations differed and the alpha channels matched.

The corrected exact CPU path retained compact translucent-quad positions relative
to the rounded camera center when all four vertices round-tripped without loss.
It projected those positions in f64 for sample culling, binning and tile replay;
other quads retained projected f32 coordinates. The slab replay matched DDA at
768² and 1536², including the 11 formerly rounded samples.

On a 1024² building view the paths differed at 903 pixels before these fixes
and 444 afterward. All 459 coplanar differences disappeared. Replaying the
remaining samples isolated 389 order differences and 55 differences from
compositing with the same layer order. The latter changed a channel by at most
one unit. That comparison used single sampling and four threads.

The correction changed the CPU output relative to older builds. The synthetic
texture golden changed at 76 samples on the chest body/lid overlap. Separate
65 × 64 side-on cuboid and 65 × 65 grazing cube tests covered boundary rays.

## Earlier V6 measurements

A retained projected quad could occupy several bins even when it lay between
sample centers. The measured optimization applied the CPU sample-gap test to
the internal pixel grid before storing a supplemental DDA quad. Its roundoff
allowance covered the entire bin and used the smaller projected triangle area.
Uncertain edges remained in the hit test; bins were allocated only for surviving
faces. The JSON flag `supplementalGeometry` described generated geometry,
including faces later culled or occluded.

On a retained-entity stress input, the directly merged build at `fd79b34` and
the same build with this optimization had the following local medians.

| Measure | Direct merge | V6 |
| --- | ---: | ---: |
| End-to-end time | 6.620 s | 5.165 s |
| Peak process working set | 3,770.4 MiB | 1,950.2 MiB |
| Peak index preparation charge | 2,861,798,768 bytes | 46,535,984 bytes |

The index charge is an internal allocation budget, distinct from process memory.
The run used Windows x86_64 GNU, Rust 1.100.1, a release diagnostics build,
128 × 128 output, 1× sampling, four threads, the default view, color materials
and 64-row DDA bands. One warmup per build preceded three alternating runs in
fresh processes. The output PNG was identical in every run. This comparison
isolates supplemental culling on a single input. Results will vary by scene.

## Historical results before the plane fix

- All 20 CPU PNGs and all 20 cost-policy PNGs matched the archived CPU reference
  byte for byte. All 20 explicitly selected DDA PNGs matched the corrected
  complete-scene branch at `b2e6cb5` byte for byte.
- Comparing DDA against CPU, 14 of 20 RGBA images matched. Six differed in
  color, with identical alpha. The two paths can order transparency differently.
  A separate slab check matched at 768² and differed at 11 pixels at 1536².
- The 4 MiB budget selected 128 rows at 1024² with 1× sampling and 40 rows at
  888 × 377 with 2× sampling. Both PNGs matched full CPU output. A truncated
  input returned exit 2 and left the previous output intact.
- The 65 × 65 grazing cube matched CPU and independent ray coverage at all
  4,225 samples. The overhang test measured actual heap usage and checked the
  exact budget and the one-byte shortfall.

## Reproduce with synthetic inputs

```sh
cargo xtask check
cargo test --locked -p blockscope-render --lib grazing_
cargo test --locked -p blockscope-render --lib exact_translucent_edges
cargo test --locked -p blockscope-render --test dda_memory
cargo test --locked -p blockscope-cli --test dda --test signs --test auto_cost
cargo clippy --locked -p blockscope-worker --target wasm32-unknown-unknown -- -D warnings
cargo build --locked --release -p blockscope-cli --features diagnostics --bin blockscope --example dda_compare
target/release/examples/dda_compare --bin target/release/blockscope --synthetic --size 64
```

Use the corresponding `.exe` filenames on Windows. The diagnostic run covers
sparse, dense, transparent and entity-only fixtures, four rounds each. The
private performance inputs are not included; these synthetic commands do not
reproduce the private-input timing comparison.

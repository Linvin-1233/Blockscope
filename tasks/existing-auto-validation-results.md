# Existing auto policy validation

Historical results only. The experimental CPU ray backend has since been removed.

Measured locally on 2026-12-21 at commit 95657851239e07613f4f398110d19416d80c0f4d.
The renderer and selection code were unchanged. The rejected selector specification
and its review task were removed before this experiment.

## Conditions

- Windows, Ryzen 5 5500, 12 logical processors, GTX 1650 SUPER, driver 32.0.16.2101.
- One release binary built with the gpu feature for every path.
- Existing default auto policy, explicit CPU, explicit GPU and explicit DDA.
- Same 26.2 client assets, nearest filtering, simple-ao-v1 and transparent background.
- Fresh process for every render. One warmup per backend, then three measured runs
  per configuration. Alternating order across rounds. Times include process startup,
  parsing, assets, geometry or indices, rendering, PNG and process exit.
- Square 384-pixel SS1 output unless listed otherwise. Default yaw 45 and elevation 30.
- Twelve configurations cover six source scene types. Several configurations reuse
  the same input. They are not independent samples of a general workload distribution.
- All 192 renders completed. No run reached the 150-second limit.

## Inputs

Private file names, commands, hashes and source statistics are retained in the local
out/auto-audit-9565785 directory. Aliases below identify the local inputs.

| Alias | Input type | Non-air blocks | Volume | Entities | Block entities |
| --- | --- | ---: | ---: | ---: | ---: |
| dense | 000001, dense catalog cube | 9,392,707 | 9,393,931 | 0 | 0 |
| thin-low | two-block-high plane | 5,248,197 | 10,504,200 | 0 | 0 |
| sparse | vss, sparse large-span build | 1,393,929 | 260,296,554 | 238 | 2753 |
| machine | small machine with entities | 2,703 | 7,514 | 6 | 12 |
| block-entities | block-entity-heavy structure | 41,127 | 65,720 | 0 | 12322 |
| signs | sign-text fixture | 6 | 60 | 0 | 4 |

## End-to-end timing

Times are medians in seconds. Ranges contain the three measured runs.

| Configuration | Size / SS / threads | Auto used | Auto | CPU | GPU | DDA | Auto range |
| --- | --- | --- | ---: | ---: | ---: | ---: | --- |
| dense | 384 / 1 / 12 | cpu | 10.623 | 10.020 | 20.708 | 18.951 | 10.245-10.660 |
| thin-low | 384 / 1 / 12 | cpu | 2.163 | 1.789 | 2.296 | 1.267 | 2.161-2.180 |
| thin-high | 1024 / 1 / 12 | cpu | 2.318 | 1.651 | 2.322 | 1.469 | 2.312-2.364 |
| sparse | 384 / 1 / 12 | cpu | 2.358 | 1.949 | 3.113 | 2.137 | 2.339-2.413 |
| machine | 384 / 1 / 12 | cpu | 0.994 | 0.604 | 1.323 | 0.864 | 0.990-1.006 |
| block-entities | 384 / 1 / 12 | cpu | 0.720 | 0.331 | 0.826 | 1.394 | 0.719-0.752 |
| signs | 384 / 1 / 12 | cpu | 0.550 | 0.559 | 1.304 | 0.562 | 0.547-0.552 |
| dense-2t | 384 / 1 / 2 | gpu | 28.564 | 22.185 | 29.702 | 60.160 | 27.950-31.270 |
| thin-2t | 384 / 1 / 2 | gpu | 2.892 | 2.187 | 2.699 | 1.315 | 2.797-3.449 |
| sparse-2t | 384 / 1 / 2 | gpu | 3.546 | 2.350 | 3.496 | 2.464 | 3.429-3.662 |
| thin-samples-high | 2048 / 2 / 12 | cpu | 2.584 | 2.012 | 2.281 | 4.697 | 2.557-2.594 |
| thin-oblique | 384 / 2 / 12 | cpu | 2.081 | 1.630 | 2.205 | 1.352 | 2.049-2.102 |

thin-oblique uses yaw 135, elevation 15 and SS2. thin-samples-high uses
2048-pixel SS2 output. thin-high uses 1024-pixel SS1 output.

## Observed selection failures

Auto selected GPU in all three two-thread configurations. Explicit CPU was faster
in all three measured rounds of each configuration. The paired ranges support a
repeatable mismatch on this host.

| Configuration | CPU range | Auto GPU range | Auto slower than CPU |
| --- | ---: | ---: | ---: |
| dense-2t | 21.630-22.370 | 27.950-31.270 | 28.8% |
| thin-2t | 2.107-2.312 | 2.797-3.449 | 32.2% |
| sparse-2t | 2.299-2.356 | 3.429-3.662 | 50.9% |

Within the CPU/GPU choices implemented by default auto, the selected backend had
the lowest explicit-backend median in 9 of 12 configurations. This descriptive count
is limited to this host and these correlated configurations. It does not measure
cross-machine accuracy. Runtime overhead remains even when the chosen backend is right.

CPU-selected auto added about 0.37-0.67 seconds in several nontrivial inputs compared
with explicit CPU. The sign fixture was essentially tied. Source inspection shows
that streaming auto samples 32 mesh pages before backend selection and may probe the
adapter before applying the existing strong-CPU cold-single-view exclusion.
This experiment does not isolate the cost of each of those operations.

## DDA opportunity and counterexample

DDA is outside the default auto candidate set. Its measured wins are additional
opportunities, separate from CPU/GPU misselection.

The thin source was faster with DDA at 384 SS1, 1024 SS1 and the tested 384 SS2
oblique view. Decoded RGBA was identical to CPU in those configurations. At 2048 SS2
the same source took about 4.70 seconds with DDA versus 2.01 seconds with CPU.
A thickness-only rule would choose incorrectly at the higher sample count.
Only one thin source was tested, so these runs cannot establish a general DDA threshold.

## Output comparison

All three measured output files had stable hashes within each configuration/backend.
CPU-selected auto matched the explicit CPU PNG bytes. GPU-selected auto matched
explicit GPU output and inherited its differences from CPU. The table gives raw
changed RGBA pixel counts and alpha differences against CPU, without exclusions.
Coverage counts pixels where exactly one output has nonzero alpha.

| Configuration | GPU changed pixels | GPU max RGBA delta | GPU alpha / coverage | DDA changed pixels | DDA max RGBA delta | DDA alpha / coverage |
| --- | ---: | --- | --- | ---: | --- | --- |
| dense | 31162 | [228, 216, 244, 255] | 20 / 7 | 112 | [80, 69, 77, 0] | 0 / 0 |
| thin-low | 7081 | [166, 185, 140, 255] | 3 / 3 | 0 | [0, 0, 0, 0] | 0 / 0 |
| thin-high | 22977 | [188, 187, 159, 0] | 0 / 0 | 0 | [0, 0, 0, 0] | 0 / 0 |
| sparse | 4074 | [222, 219, 216, 255] | 8 / 1 | 2 | [27, 27, 27, 0] | 0 / 0 |
| machine | 4658 | [99, 109, 39, 0] | 0 / 0 | 0 | [0, 0, 0, 0] | 0 / 0 |
| block-entities | 13781 | [157, 181, 181, 0] | 0 / 0 | 33 | [57, 81, 81, 0] | 0 / 0 |
| signs | 2516 | [116, 90, 50, 255] | 20 / 1 | 0 | [0, 0, 0, 0] | 0 / 0 |
| dense-2t | 31162 | [228, 216, 244, 255] | 20 / 7 | 112 | [80, 69, 77, 0] | 0 / 0 |
| thin-2t | 7081 | [166, 185, 140, 255] | 3 / 3 | 0 | [0, 0, 0, 0] | 0 / 0 |
| sparse-2t | 4074 | [222, 219, 216, 255] | 8 / 1 | 2 | [27, 27, 27, 0] | 0 / 0 |
| thin-samples-high | 211729 | [55, 58, 49, 0] | 0 / 0 | 0 | [0, 0, 0, 0] | 0 / 0 |
| thin-oblique | 7948 | [113, 80, 74, 64] | 1 / 1 | 0 | [0, 0, 0, 0] | 0 / 0 |

Speed alone cannot establish compatibility with CPU exact. GPU output differed from
CPU in every tested configuration. DDA differences on the dense, sparse and
block-entity-heavy inputs remain unattributed in this experiment.

## Rule decisions from this evidence

1. Apply already-decisive CPU exclusions before expensive selection work. The existing
   cold single-view, at-least-eight-worker condition already fixes the backend to CPU.
   Checking it before adapter probing and sampled meshing can preserve the current
   choice while reducing overhead. This is the first narrowly supported change.
2. On this host, prefer CPU for cold single-image jobs instead of trusting the current
   low-thread GPU cost fit. The three two-thread counterexamples support a conservative
   local choice. They do not justify changing all hardware to the same policy or inventing
   a new universal thread, triangle or transparency threshold.
3. Keep DDA explicit. A thin-scene recommendation must include sampling load and output
   validation. The measured high-sample reversal rules out an unconditional thin-scene
   switch. There is insufficient independent thin-scene evidence to ship a threshold.

No selector implementation or new cost model was added. These decisions are bounded
by the measured cold CLI workload. Warm interactive sessions, other GPU hardware,
multi-view jobs and other resource packs were not measured.

## Reproduction

Local scripts, per-run commands, stdout JSON, stderr, PNGs, file hashes, working-set
peaks, input statistics and individual timings remain under out/auto-audit-9565785.
The directory is git-ignored and contains private source path mappings. The summary
checks the expected run count, exit status, hashes, deterministic outputs and CPU
fallback parity before producing this report.

```powershell
cargo build --offline --locked --release -p blockscope-cli --features gpu --bin blockscope
python out/auto-audit-9565785/audit.py
python out/auto-audit-9565785/focused.py
```

The local scripts resume completed records. Use a fresh output directory to collect
a new timing series. Their case paths are local and are not portable repository fixtures.

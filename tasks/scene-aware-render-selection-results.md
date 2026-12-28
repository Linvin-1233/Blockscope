# Scene-aware selection candidate validation

These are the contributor's December 12, 2026 results from [PR #43](https://github.com/Linvin-1233/Blockscope/pull/43), integrated through [PR #45](https://github.com/Linvin-1233/Blockscope/pull/45). The original report identifies candidate `c48caa0` and baseline `b5bf211`. The repository contains the summary, not the raw benchmark logs.

The advice below describes the original experiment. Current builds report the fitted comparison under `dda.reference`, separately from the active render path. See the [selection spec](scene-aware-render-selection-spec.md) for the scope and rationale.

## Original-input replay

All twenty decodable original inputs preserved CPU PNG bytes and logical statistics at 128 pixels square, supersampling one, four threads, and built-in colors. The remaining original input reproduced its existing truncated-NBT error. Seventeen successful cases were excluded from DDA advice by retained entities or block entities, two by calibration scope, and one received DDA advice.

Decision overhead had a median of 1.85 microseconds and a maximum of 2.21 milliseconds in the recorded replay.

## Resolution holdout

| Output | Predicted CPU / DDA ms | Advice / executed | Existing auto ms | Candidate ms | Explicit CPU ms | Explicit DDA ms |
| --- | --- | --- | --- | --- | --- | --- |
| 768 square | 1459.4 / 1154.9 | DDA / CPU | 1516.7 | 1532.6 | 1529.5 | 1187.6 |
| 1536 square | 1497.0 / 1679.2 | CPU / CPU | 1571.3 | 1574.2 | 1619.9 | 1840.5 |

The existing policy, candidate, and explicit CPU produced identical PNGs in both settings. Explicit DDA matched the 768-pixel PNG. At 1536 pixels it changed eleven color pixels, ten beyond a one-channel-unit tolerance, with a maximum difference of 33 and identical alpha.

## Budget and dispatch checks

At a four-MiB pixel budget, a 1024-pixel-square ss1 case selected 128 rows and measured 3,670,016 bytes of pixel buffers. An 888 by 377 ss2 case selected forty rows and measured 3,978,240 bytes. PNGs and logical statistics matched CPU references.

Legacy Text2, Text3, and Text4 glyph cases passed. An impossible row budget preserved an existing target. A separately recorded GPU-enabled check verified actual dispatch and equal PNGs on an RTX 3060 Ti. GPU cost calibration remains separate.

The candidate author recorded 1,075 workspace tests passing and sixteen existing ignored tests, plus focused GPU-feature checks. The later independent five-version benchmark executed CPU for all twenty 128-pixel cases. Its PNGs matched the baseline, and its summed median elapsed time was 26.530 seconds versus 25.973 seconds for archived original CPU.

Private inputs, client assets, local paths, rendered images, executable files, and raw benchmark logs are retained locally.

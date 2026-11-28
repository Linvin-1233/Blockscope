# Interactive Pipeline Performance

This page records the interactive GPU path: the compact region arena drawn by
`GpuFrameSession::new_interactive`, measured with per-pass timestamp queries.
It is separate from [performance.md](performance.md) because the measurement
contract is different. Offline numbers are wall-clock including readback;
interactive numbers here are GPU time from `TIMESTAMP_QUERY`, with a
`wall_clock` fallback on adapters without it.

## Method

```bash
cargo run --release -p blockscope-cli --features gpu --example frame_session_bench -- \
  fixtures/private/<scene>.litematic [--jar <client.jar>] \
  [--width 1920 --height 1080 --frames 120] [--camera-script <path>]
```

Every frame is `render_frame_no_readback` followed by `wait_for_gpu`. GPU time
comes from four timestamp slots: opaque pass begin/end, translucent pass
begin/end. Results are resolved at the end of the frame and read at the start
of the next, so each row reports the previous frame's GPU time. p50 and p95
are over all frames. The bench runs the sorted-translucent session, then the
instanced WBOIT baseline, then the sorted session again; the **second** sorted
pass is the honest comparison because the first session pays atlas
construction and pipeline warm-up that leaks into GPU timing even after a
warm-up frame.

Reference host: Windows 11, Ryzen 5 5500, NVIDIA GTX 1650 SUPER 4 GB, D3D12,
1 ns timestamp granularity, 12 mesh threads, release build. The adapter's
`min_uniform_buffer_offset_alignment` is 64.

## Compact arena

Every opaque/cutout quad is encoded once at session construction. Quads that
are axis-aligned on the 1/16 grid inside one region become a 32-byte
`CompactQuad`; everything else keeps the 92-byte full record in a global
fallback buffer. Across every fixture measured so far the fallback count is
zero: real block geometry always qualifies.

| Scene                |     Quads | Resident before | Resident after | Ratio | Fallback |
| -------------------- | --------: | --------------: | -------------: | ----: | -------: |
| `000002` color       | 2,301,567 |         201.9 MB |         70.2 MB |  2.87 |        0 |
| `2w...` color        | 10,562,942 |         931.2 MB |        322.4 MB |  2.89 |        0 |
| `000001` color       | 87,884,623 |        ~7,444 MB |      2,609.6 MB |  2.85 |        0 |

`000001` does not fit the 2.30 GB working set of the 4 GB card even after
compaction. The admission check refuses the session with
`BACKEND_UNAVAILABLE` and the exact byte count instead of overcommitting. An
8 GB card fits it.

## Frame time, 2026-11-28

`000002` is a solid `370^3` material cube, color-only, 1,846 translucent
quads. `2w...` is a `2050 x 2 x 2562` flat terrain, color-only, 100,622
translucent quads. Both are stress scenes; neither is a typical hollow build.

### `000002` color, 1920x1080, 120 frames, orbit

| Session          | Frame p50 | Frame p95 | GPU frame p50 | GPU opaque p50 | GPU translucent p50 | Visible quads | Regions |
| ---------------- | --------: | --------: | ------------: | -------------: | ------------------: | ------------: | ------: |
| sorted (warm)    |   3.10 ms |   4.16 ms |       2747 us |        2675 us |               63 us |     1,150,494 | 24/24   |
| instanced WBOIT  |   3.16 ms |   4.04 ms |       2752 us |        2681 us |               61 us |     1,150,494 | 24/24   |

720p measures within 1% of 1080p (2761 us vs 2747 us GPU frame). The scene is
geometry-bound, not fill-bound. With 1,846 translucent quads the two
strategies are indistinguishable.

### `2w...` color, 1920x1080, 60 frames, orbit

| Session          | Frame p50 | Frame p95 | GPU frame p50 | GPU opaque p50 | GPU translucent p50 | Visible quads | Regions |
| ---------------- | --------: | --------: | ------------: | -------------: | ------------------: | ------------: | ------: |
| sorted (warm)    |  31.48 ms |  47.27 ms |      28,840 us |       12,765 us |           15,938 us |     5,281,471 | 99/99   |
| instanced WBOIT  |  14.12 ms |  15.12 ms |      13,286 us |       12,765 us |              511 us |     5,281,471 | 99/99   |

This is the clearest result so far and it reverses the earlier finding in
`tasks/3d-interactive-engine-feasibility.md`, which recorded instanced WBOIT
as slower (46 ms vs 37 ms). That comparison was wall-clock including readback.
Under GPU time the opaque passes are identical to the microsecond, and the
translucent pass is **511 us with WBOIT against 15,938 us with CPU sorting**,
a 31x difference. Wall-clock p95 drops from 47 ms to 15 ms because the CPU
sort's jitter is gone.

The 15.9 ms is GPU time, not CPU projection. `draw_parts` creates a fresh
vertex buffer per translucent batch every frame through `create_buffer_init`,
and the timestamp bracket around it includes those uploads and submits. The
sorted path is therefore not "CPU-bound"; it is allocation-bound on the GPU
side. The same effect appears at small scale on the parity scene, where 10
translucent quads cost 1,194 us against 8 us for 30 opaque quads.

## What this changes

- The compact arena meets its byte target on every scene: 2.85-2.89x under
  the full record, with zero fallback.
- Instanced WBOIT should become the default interactive translucent path,
  not an opt-in baseline. The spec's "evaluate Sodium-style per-page sorting
  first" was based on the wall-clock comparison and should be revisited: WBOIT
  is order-independent, needs no per-frame CPU work, and already exists.
- A hollow textured build has not been measured. `000001` is 99.987% non-air
  by `inspect` and is treated here as a solid stress cube; the 60 fps claim
  for typical builds remains unverified until a hollow fixture is benchmarked.
- Dynamic uniform offsets are padded to the device alignment. A 16-byte
  stride passes every test with up to four regions and fails D3D12 validation
  on the fifth; the regression test uses eight regions.

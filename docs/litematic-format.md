---
title: "Litematic Format"
description: "NBT container structure, packed block indices, signed region coordinates, entity origins, overlap semantics, and scene hashes."
---

A Litematic file stores named regions with independent palettes, packed block indices, and entity records. Parsing validates the container before scene conversion normalizes coordinates and computes statistics. Region statistics count stored cells independently; mesh generation resolves overlaps before emitting faces.

The examples use a region `A` containing one stone block. They derive its coordinates and packed index, then add an overlapping air region to distinguish stored non-air counts from visible geometry.

## Container decoding and fields

`LitematicFile::parse_bytes` detects gzip (including concatenated members), zlib, or uncompressed NBT from the header. It reads big-endian numbers and accepts Java modified UTF-8 as well as standard four-byte UTF-8 sequences. Normal decoding rejects extra decompressed bytes after the root tag. Decompression failures, malformed NBT, and decoder budget errors surface as `INVALID_NBT`.

The root and each region are `Compound` tags. The table shows common encodings. Scalar integer fields also accept `Byte`, `Short`, `Int`, or `Long` values that fit the target range.

| Scope | Field | Type and requirements |
| --- | --- | --- |
| Root | `Version` | Required `Int`, 1–7. Missing or mistyped: `INVALID_LITEMATIC`. Outside the supported range: `UNSUPPORTED_LITEMATIC_VERSION` |
| Root | `SubVersion`, `MinecraftDataVersion` | Optional `Int`. The former appeared in v7. The latter defaults to `-1` |
| Root | `Metadata`, `Regions` | Required `Compound` tags. Metadata can be empty. `Regions` must contain at least one named region. Invalid structure: `INVALID_LITEMATIC` |
| Region | `Position`, `Size` | Required `Compound{x,y,z}` or a `List` of exactly three `Int` values. Sizes can be negative but not zero |
| Region | `DataVersion` | Optional `Int`. Overrides the root `MinecraftDataVersion` for this region |
| Region | `BlockStatePalette` | Nonempty `List<Compound>`, one entry per palette slot |
| Region | `BlockStates` | Required `LongArray` of tightly packed palette indices in cell order |
| Region | `TileEntities`, `Entities` | Optional `List<Compound>` for block entities and ordinary entities, respectively |
| Region | `PendingBlockTicks`, `PendingFluidTicks` | Optional `List<Compound>`, introduced in v3 and v5 respectively. Nonempty lists trigger `PENDING_TICKS_IGNORED`. The parser counts ticks but never runs them |

A successful `parse_bytes` call establishes container validity only. `LitematicFile::into_scene` validates the palette, every index, and the entities before computing bounds, statistics, and diagnostics. `blockscope validate model.litematic` performs both steps.

## Region coordinates and cell order

Let `A` have `Position = [10,20,30]` and `Size = [-2,-3,-4]`. The size includes the starting cell. On each axis, a starting position `p` and signed size `s` put the opposite cell at `p + s - sign(s)`. Take the smaller endpoint as `origin` and `abs(s)` as `size`. A zero extent, an endpoint outside the coordinate limit, or region volume overflow produces `INVALID_REGION_BOUNDS`.

| Check | Result for A |
| --- | --- |
| Minimum corner `origin` and dimensions `size` | `[9,18,27]` and `[2,3,4]`, for 24 cells |
| Exclusive upper bound `origin + size` | `[11,21,31]` |
| Scene position `[10,20,29]` minus `origin` | Local position `[1,2,2]` |
| Zero-based index `i = (y × sizeZ + z) × sizeX + x` | `(2 × 4 + 2) × 2 + 1 = 21` |

**Negative sizes shift the minimum corner without reversing the indices.** X advances first, then Z, then Y. `Metadata.Origin` does not enter the calculation.

### Palette validation and cross-word indices

Each `BlockStatePalette` entry needs a string `Name`. A bare name gets the `minecraft:` namespace. Empty names, whitespace, an empty namespace or path, and multiple colons trigger `UNSUPPORTED_PALETTE_FORMAT`. Optional `Properties` is a compound of string values. Sorting its keys gives a canonical state such as `minecraft:oak_stairs[facing=east,half=top]`. Invalid palette structure or property types produce `INVALID_PALETTE`.

Let `N` count all palette entries, even unused ones. Each cell occupies `b = max(2, ceil(log2(N)))` bits. `PackedIndices` accepts up to 32 bits. A volume of `V` cells needs `ceil(V × b / 64)` longs.

| Palette entries | 1–4 | 5–8 | 9–16 | 17–32 | 33–64 | 65–128 |
| --- | --- | --- | --- | --- | --- | --- |
| Bits per cell | 2 | 3 | 4 | 5 | 6 | 7 |

Treat each decoded `long` as an unsigned 64-bit pattern and read from least to most significant bit. Cell `i` starts in word `floor(i × b / 64)` at bit `(i × b) mod 64`. If the entry crosses the boundary, read its remaining high bits from the low end of the next word. There is no alignment gap.

For a six-entry palette in `A`, with air at slot 0 and stone at slot 5, the 24 cells need 72 bits, or two longs. Cell 21 starts at bit 63. Its palette index `5` is binary `101`: the low bit `1` occupies the highest bit of the first word, and `10` occupies the lowest two bits of the second. With every other cell set to air, the signed NBT values are `[-9223372036854775808, 2]`.

- Empty or short array, or any nonzero extra word: `BLOCK_STATE_DATA_LENGTH_MISMATCH`.
- Extra words all zero: discard them and report `BLOCK_STATE_PADDING_IGNORED`. This accepts SlopeCraft 5.x files that allocate `V × b` longs instead of that many bits.
- Index at least `N`: `INVALID_PALETTE_INDEX`. The error gives the region, local coordinates, cell index, and palette ID.

## Block-entity and ordinary-entity coordinates

At `[10,20,29]`, a block entity stores integer local coordinates `[1,2,2]`. An ordinary entity stores `Pos = [0,0,-1]` relative to `Position`. For ordinary entities, `local_pos = Pos + Position - origin`: add `abs(Size) - 1` on each negative axis. Do not apply this offset to block entities.

| Rule | `TileEntities` | `Entities` |
| --- | --- | --- |
| v1 payload | `TileNBT` inside a wrapper | `EntityData` inside a wrapper |
| v2 onward | Entire list entry | Entire list entry |
| Position | Integer `x,y,z` or a three-integer `Pos` list | Three-number `Pos` list, usually `Double`. May fall outside the region, as with paintings and item frames |
| Missing ID | `unknown` and `MISSING_BLOCK_ENTITY_ID` | Bare IDs get the default namespace. Missing or invalid IDs become `minecraft:unknown` with `MISSING_ENTITY_ID` |
| Duplicate position in a region | Last entry wins with `DUPLICATE_BLOCK_ENTITY`. Results are sorted by position | Keep all valid entries in their original order |

Both kinds keep the original payload in `data`. For v1, the parser looks first in the wrapper for position and in the payload for `id`, then checks the other location if absent. Nonempty lists must have element type `Compound`. A mistyped ordinary entity list fails the file with `INVALID_LITEMATIC`.

- Block entities without a valid position are skipped. `MISSING_BLOCK_ENTITY_POSITION` reports the number skipped per region. Positions inside `components` are ignored. A position outside `[0, size)` drops that entry with `OUT_OF_BOUNDS_BLOCK_ENTITY`. A missing or malformed v1 `TileNBT` or a malformed block entity list still produces `INVALID_BLOCK_ENTITY`.
- A missing or malformed ordinary entity payload or position, a non-finite position, or a normalized position beyond the coordinate limit drops that entry with `INVALID_ENTITY`. `Rotation` is `[yaw,pitch]` in degrees, defaulting to `[0,0]`. `Motion` is an optional three-component velocity. Malformed optional fields also trigger `INVALID_ENTITY`, but the parser keeps the entity and uses the default rotation or omits velocity.

In source builds, `--no-entities` hides ordinary entities and their attachments. `--no-block-entity-details` hides NBT-dependent details such as sign text. By contrast, `--ignore-block-entity-nbt` decodes `TileEntities` as an empty list. Skipped fields still require valid lengths, nesting and complete payloads. The CLI `blockscope FILE` command skips hidden inventories and book pages while retaining visible items and sign text. Other commands use the full parser.

## Region overlap and manifest statistics

In the example, region `B` contains one air cell at `[10,20,29]`, covering the stone in `A`. Regions from a file enter the scene in lexicographic name order. The last region covering a block position takes precedence, **including air cells**. Callers building a `Scene` directly control precedence through the order of the regions they pass in.

- `statistics.volume = 25`, `air = 24`, `nonAir = 1`. Statistics sum the regions independently. `statistics.blocks` combines counts by canonical state, including air. Air means `minecraft:air`, `minecraft:cave_air`, or `minecraft:void_air`, regardless of palette slot.
- `bounds.volume = 24`. The enclosing box uses `[min, maxExclusive)`. It counts overlaps once and includes gaps between disjoint regions. Volume is `null` if it overflows `u64`.
- `REGION_OVERLAP` measures the intersection of region boxes. It lists at most 64 pairs and reports the number omitted. `EMPTY_REGION` requires the entire palette to contain only air states.
- Without entities or other extra geometry, `blockscope mesh model.litematic --json` reports 0 `quads`. Remove `B` and the stone has 6 faces. See [Mesh Geometry](/mesh-geometry).

### Metadata validation

Every field inside `Metadata` is optional. A wrong type for a recognized field produces `INVALID_METADATA`. A discrepancy produces `METADATA_MISMATCH` without changing the scene.

| Fields | Interpretation |
| --- | --- |
| `RegionCount`, `TotalVolume`, `TotalBlocks` | Compare with region count, sum of region volumes, and non-air cell count, respectively. Ignore negative declarations |
| `BlockEntityCount`, `BlockTickCount` | Compare nonnegative values with retained block entities and pending block ticks, excluding fluid ticks |
| `EnclosingSize`, `Origin` | Same encoding as `Position`. Compare absolute extents with the scene dimensions. Record `Origin` only |
| `Name`, `Author`, `Description`, `TimeCreated`, `TimeModified`, `McDataVersion`, `McVersion` | Preserve declared values. For the `PreviewImageData` `IntArray`, keep only the length |

A root `MinecraftDataVersion` of 0–1630 triggers `UNSUPPORTED_DATA_VERSION`. This predates 1.13.2. The parser preserves the names and does not apply Minecraft data upgrades or renames.

## Manifest and hash semantics

`inspect --json` produces a manifest with `schemaVersion: 1`. Both hashes are lowercase hexadecimal SHA-256 values with different scopes:

- `inputHash` covers the original file bytes. Recompression or an author edit can change it.
- `sceneHash` uses `blockscope-scene-v1`. It covers `Version`, the root data version, scene bounds, and the ordered regions with their names, normalized bounds, data versions, full ordered palettes, bit widths, volumes, and retained packed words. It also covers parsed fields and original payloads of both kinds of entities and the counts of both kinds of pending ticks.

Changing only the author, `SubVersion`, diagnostics, or accepted zero padding does not change `sceneHash`. Reordering the palette and remapping the indices can change it even when the image looks identical. Resource packs, cameras, and drawing options are absent, so the hash alone is not a cache key for an image.

## Default input limits

| Scope | `DecodeLimits` / `LitematicLimits` defaults |
| --- | --- |
| Raw input | 64 MiB |
| Decompressed data and decoded allocation budget | 512 MiB each, checked separately. CLI `blockscope FILE` and `bench` allow 16 GiB decompressed with the same 512 MiB allocation budget |
| NBT depth and tag count | 64 and 4,000,000 |
| Single list and single array | 4,000,000 and 64,000,000 elements |
| Single string | Configured limit 1 MiB. The file's `u16` length can encode at most 65,535 bytes |
| Region count and absolute coordinate | 1,024 and 30,000,000 |
| Single region and total region volume | 100,000,000 and 200,000,000 cells |
| Palette, block entities, ordinary entities, block ticks, fluid ticks | 1,000,000 entries per list, per region |

Excess region counts, volumes, and list lengths generally produce `RESOURCE_LIMIT`. Excess block entities produce `BLOCK_ENTITY_LIMIT_EXCEEDED`. The CLI's `--force-limits` raises selected budgets but leaves coordinate, nesting, and list limits in place.

## Verification and format sources

- Compression, truncation, and limits: `crates/nbt/tests/decode.rs` and `crates/litematic/tests/container.rs`. For packed index round trips, see `crates/scene/tests/properties.rs`.
- Entities, padding, counts, and overlaps: `crates/litematic/tests/region_data.rs`, `scene.rs` in the same directory, and `crates/mesh/tests/view.rs`. For hash and manifest comparisons, see `crates/scene/tests/hash.rs` and `crates/cli/tests/golden.rs`.

The format references are Litematica's LGPL-3.0 [file reader and writer](https://github.com/maruohon/litematica/blob/dc426db5b2ff93cc56790287d203d03944facf5d/src/main/java/fi/dy/masa/litematica/schematic/LitematicaSchematic.java), [bit array](https://github.com/maruohon/litematica/blob/dc426db5b2ff93cc56790287d203d03944facf5d/src/main/java/fi/dy/masa/litematica/schematic/container/LitematicaBitArray.java), [metadata](https://github.com/maruohon/litematica/blob/dc426db5b2ff93cc56790287d203d03944facf5d/src/main/java/fi/dy/masa/litematica/schematic/SchematicMetadata.java), and [legacy tight packing](https://github.com/maruohon/litematica/blob/27efd02b5f691a8999f1ac3854269f9fa202b5ca/src/main/java/litematica/schematic/container/TightLongBackedIntArray.java). Blockscope does not copy their code. `Standalone-Litematic-Renderer` has no license and serves only as a behavioral reference, not a source of code or assets.

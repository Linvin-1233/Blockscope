---
title: "Litematic Format"
description: "Supported Litematic structures, coordinate normalization, packed block states, diagnostics, and input limits."
---

This document records the `.litematic` semantics verified or explicitly adopted in Phase 1. The implementation refers to the public source of upstream Litematica (LGPL-3.0) without copying its code:

- [LitematicaSchematic.java](https://github.com/maruohon/litematica/blob/dc426db5b2ff93cc56790287d203d03944facf5d/src/main/java/fi/dy/masa/litematica/schematic/LitematicaSchematic.java)
- [LitematicaBitArray.java](https://github.com/maruohon/litematica/blob/dc426db5b2ff93cc56790287d203d03944facf5d/src/main/java/fi/dy/masa/litematica/schematic/container/LitematicaBitArray.java)
- [SchematicMetadata.java](https://github.com/maruohon/litematica/blob/dc426db5b2ff93cc56790287d203d03944facf5d/src/main/java/fi/dy/masa/litematica/schematic/SchematicMetadata.java)
- Legacy tight-packing reference: [TightLongBackedIntArray.java](https://github.com/maruohon/litematica/blob/27efd02b5f691a8999f1ac3854269f9fa202b5ca/src/main/java/litematica/schematic/container/TightLongBackedIntArray.java)

`Standalone-Litematic-Renderer` has no LICENSE. It is used only to observe behavior, not as a source of code or assets.

## 1. Top-Level Structure

The root tag is a Compound:

```text
Version                 Int
SubVersion              Int, optional, introduced in v7
MinecraftDataVersion    Int
Metadata                Compound
Regions                 Compound<regionName, Region>
```

The implementation supports `Version` values `1..=7`. A missing or out-of-range value returns `UNSUPPORTED_LITEMATIC_VERSION`. A missing `MinecraftDataVersion` is recorded as `-1`.

Missing or incorrectly typed `Metadata` or `Regions`, or an empty `Regions`, returns `INVALID_LITEMATIC`.

## 2. Metadata

The following fields are read and remain `None` when absent. They are hints only; statistics come from the actual block data:

```text
Name, Author, Description
EnclosingSize       Compound{x,y,z} or IntList[3]
Origin              Compound{x,y,z}
TimeCreated, TimeModified
RegionCount
TotalVolume, TotalBlocks
BlockEntityCount, BlockTickCount
McDataVersion, McVersion
PreviewImageData    IntArray, only its length is recorded
```

A `METADATA_MISMATCH` diagnostic is emitted when `RegionCount`, `TotalVolume`, `TotalBlocks`, `BlockEntityCount`, or `BlockTickCount` differs from the computed value. A mismatch between `EnclosingSize` and scene bounds also emits a diagnostic.

## 3. Region Fields

Each region is a Compound:

```text
Position            Compound{x,y,z}
Size                Compound{x,y,z}, negative values allowed
DataVersion         Int, optional
BlockStatePalette   List<Compound>
BlockStates         LongArray
TileEntities        List<Compound>, optional
Entities            List<Compound>, optional
PendingBlockTicks   List<Compound>, v3+
PendingFluidTicks   List<Compound>, v5+
```

`Position` and `Size` also accept `List<Int>[3]` for compatibility.

### 3.1 Negative Sizes and Coordinate Normalization

Litematica's `Size` is a directional vector from `Position` to the opposite corner, so its components may be negative. Normalization uses:

```text
end_offset = size > 0 ? size - 1 : size + 1
end        = position + end_offset
min        = min(position, end)
max        = max(position, end)
abs_size   = max - min + 1
```

For example, `Position = [10,20,30]` and `Size = [-2,-3,-4]` produce `origin = [9,18,27]`, `size = [2,3,4]`, and volume `24`.

`Size == 0` on any axis, coordinates outside the configured range, or volume overflow returns `INVALID_REGION_BOUNDS`.

### 3.2 Index Order

Local block indices advance fastest along x, then z, then y:

```text
index = y * sizeX * sizeZ + z * sizeX + x
```

## 4. BlockStatePalette and BlockStates

### 4.1 Palette

Each palette entry is a Compound:

```text
Name        String, for example minecraft:oak_stairs
Properties  Compound<String, String>, optional
```

Rules:

- Names without a namespace receive `minecraft:`.
- `Properties` are sorted by key into a `BTreeMap` to form a canonical `BlockStateKey`.
- Empty names, whitespace, multiple colons, or non-string properties return `UNSUPPORTED_PALETTE_FORMAT` / `INVALID_PALETTE`.
- Minecraft datafixer renaming is not performed. Data versions before 1.13.2 retain their original names and emit an `UNSUPPORTED_DATA_VERSION` diagnostic.

### 4.2 Bit Width

```text
bits = max(2, ceil(log2(palette_len)))
```

| Palette entries | bits |
| --------------- | ---- |
| 1-4             | 2    |
| 5-8             | 3    |
| 9-16            | 4    |
| 17-32           | 5    |
| 33-64           | 6    |
| 65-128          | 7    |

### 4.3 Packing

`BlockStates` uses tight LSB-first packing; entries may cross 64-bit boundaries:

```text
start_offset = index * bits
start_array  = start_offset / 64
start_bit    = start_offset % 64
end_array    = ((index + 1) * bits - 1) / 64
```

Within one long, values are extracted by shifting right. Across longs, the next long is shifted left by `64 - start_bit` and combined. `bits` is at most 32; the mask is `(1 << bits) - 1`.

The `LongArray` length must be at least:

```text
ceil(volume * bits / 64)
```

A shorter array returns `BLOCK_STATE_DATA_LENGTH_MISMATCH`. SlopeCraft 5.x writes `volume * bits` extra longs and leaves the excess as 0. For compatibility, extra longs are accepted **only when all trailing values are zero**; parsing continues after truncation and emits a `BLOCK_STATE_PADDING_IGNORED` warning. Nonzero trailing data still returns `BLOCK_STATE_DATA_LENGTH_MISMATCH`. Every index must be smaller than the palette length; otherwise `INVALID_PALETTE_INDEX` is returned with the local coordinates in the error message.

For example, `bits = 2` and values `[0,1,2]` pack as `0b10_01_00 = 36`.

## 5. Block Entities

### 5.1 v1

`TileEntities` elements are wrappers:

```text
TileNBT     Compound, the actual block entity NBT
x, y, z     Int, region-local coordinates
```

### 5.2 v2+

`TileEntities` elements are the block entity NBT directly:

```text
id          String
x, y, z     Int, region-local coordinates
...         remaining block entity fields
```

Positions also accept `Pos: List<Int>[3]` for compatibility.

### 5.3 Policy

- Coordinates must lie in `[0, size)`. Out-of-bounds entries emit an `OUT_OF_BOUNDS_BLOCK_ENTITY` warning and are discarded without failing the whole job.
- At duplicate coordinates, the later entry replaces the earlier one and emits a `DUPLICATE_BLOCK_ENTITY` warning.
- A missing `id` becomes `unknown` and emits a `MISSING_BLOCK_ENTITY_ID` warning.
- Structural errors such as a missing position or `TileNBT` return `INVALID_BLOCK_ENTITY`.
- `BlockEntity.data` preserves the full original NBT; `id` and `local_pos` are extracted indices.

## 6. Entities and Pending Ticks

### 6.1 Entity Format

- **v1:** `Entities` elements are wrappers:

  ```text
  Pos          List<Double>[3], relative to the region's Position corner
  EntityData   Compound, full entity NBT
  id           String, optional fallback for EntityData.id
  ```

- **v2+:** `Entities` elements are entity NBT compounds directly:

  ```text
  id           String
  Pos          List<Double>[3], relative to the region's Position corner
  Rotation     List<Float>[2], yaw/pitch in degrees, optional
  Motion       List<Double>[3], optional
  ...          remaining entity fields
  ```

Parsed results are stored in `Region.entities`. `Entity` fields:

- `id`: normalized resource location; IDs without a namespace receive `minecraft:`.
- `local_pos`: region-local coordinates normalized to `Region.origin` (the minimum corner).
- `rotation`: `[yaw, pitch]`, defaulting to `[0, 0]` when missing or invalid.
- `motion`: optional velocity vector; `None` when missing or invalid.
- `data`: original entity payload NBT; `EntityData` for v1 and the entire compound for v2+.

### 6.2 Coordinate Normalization

Litematica's `Pos` is relative to the region's `Position` corner, whereas the Scene IR's `origin` is the minimum corner. Convert each axis as follows:

```text
local = raw_pos                              if Size > 0
local = raw_pos + (abs(Size) - 1)            if Size < 0
```

Entities may lie outside the block region (for example paintings and item frames). Positions need only be finite and have an absolute value no greater than `max_coordinate`.

### 6.3 Diagnostics

- Missing or invalid `id`: use `minecraft:unknown` and emit a `MISSING_ENTITY_ID` warning.
- Non-compound element, missing/invalid `Pos`, non-finite position, or coordinates beyond the limit: skip the entity and emit an `INVALID_ENTITY` warning.
- Invalid `Rotation` / `Motion`: retain the entity with defaults/`None` and emit an `INVALID_ENTITY` warning.
- One damaged entity does not abort the file; an incorrectly typed `Entities` list still produces a hard error at the container layer.
- `PENDING_TICKS_IGNORED` still applies to pending block/fluid ticks; `ENTITIES_IGNORED` has been removed.

A region whose palette contains only air states emits an `EMPTY_REGION` informational diagnostic.

## 7. Region Order and Overlap

`Regions` is an NBT Compound and is sorted lexicographically by key after decoding. This order is deterministic:

- Rendering overlays regions in sorted order: **later regions overwrite earlier regions**.
- Each overlapping pair emits a `REGION_OVERLAP` warning with the overlap volume. At most 64 are emitted; the rest are combined into one summary diagnostic.
- Material statistics count each region separately, so overlaps are counted once in every participating region. Manifest `statistics.volume` sums region volumes, whereas `bounds.volume` is the union bounding-box volume; they may differ.

## 8. Input Limits

Defaults are defined in `LitematicLimits` and `DecodeLimits`:

| Limit                | Default     |
| -------------------- | ----------- |
| Raw input            | 64 MiB      |
| Decompressed NBT     | 512 MiB     |
| NBT depth            | 64          |
| NBT tags             | 4,000,000   |
| Regions              | 1024        |
| Single-region volume | 100,000,000 |
| Total volume         | 200,000,000 |
| Palette entries      | 1,000,000   |
| Absolute coordinate  | 30,000,000  |
| Block entities       | 1,000,000   |
| Entities             | 1,000,000   |
| Pending ticks        | 1,000,000   |

All multiplication, offset, and length checks use checked arithmetic. Exceeding a limit returns `RESOURCE_LIMIT` or the corresponding dedicated error.

## 9. Error Codes

| Error code                         | Meaning                                             |
| ---------------------------------- | --------------------------------------------------- |
| `INVALID_NBT`                      | Underlying NBT/compression parsing failed            |
| `INVALID_LITEMATIC`                | Missing or incorrectly typed top-level structure    |
| `UNSUPPORTED_LITEMATIC_VERSION`    | `Version` is outside 1-7                             |
| `INVALID_METADATA`                 | Incorrect metadata field type                       |
| `INVALID_REGION_BOUNDS`            | Zero size, out-of-range coordinate, or bound overflow |
| `RESOURCE_LIMIT`                   | Configured budget exceeded                          |
| `INVALID_PALETTE`                  | Incorrect palette structure or property type        |
| `UNSUPPORTED_PALETTE_FORMAT`       | Palette is not the modern `Name`/`Properties` format |
| `BLOCK_STATE_DATA_LENGTH_MISMATCH` | `BlockStates` length does not match volume/bit width |
| `INVALID_PALETTE_INDEX`            | Block index outside the palette                     |
| `INVALID_BLOCK_ENTITY`             | Incorrect block entity structure                    |
| `BLOCK_ENTITY_LIMIT_EXCEEDED`      | Block entity count exceeds the limit                |

## 10. Validation

- `crates/litematic/tests/container.rs`: container, metadata, negative sizes, limits.
- `crates/litematic/tests/region_data.rs`: palette, packing, block entities.
- `crates/litematic/tests/scene.rs`: Scene, statistics, metadata diagnostics, overlaps.
- `crates/cli/tests/golden.rs`: golden manifests for v1/v6/v7, multiple regions, negative sizes, all-air regions, and a 33-entry palette.
- `crates/litematic/tests/real_files.rs`: private real files via `LITEMATIC_FIXTURES_DIR`; ignored by default.
- `crates/nbt/tests/properties.rs` and `crates/scene/tests/properties.rs`: random bytes do not panic; packed indices round-trip.

## 11. Known Gaps

- Pre-1.13 datafixer renaming and legacy palette variants.
- Entity and pending-tick execution/rendering.
- Typed block entity rendering (chests are supported; signs, banners, heads, and others need later phases).
- Texture animation playback (only the first frame is sampled).
- Diagnostics summarize overlaps beyond 64 region pairs; a complete overlap graph needs a later phase.

These boundaries do not affect Phase 1's parsing, statistics, diagnostics, and manifest goals.

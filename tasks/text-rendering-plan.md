# Implementation Plan: text-rendering

**Status:** Completed  
**Spec:** `tasks/text-rendering-spec.md`  
**Capability map:** `tasks/entity-rendering-capability-map.md`

## Overview

Create `blockscope-text`, a shared text component/font/layout/quad layer for signs
and text displays. It loads vanilla font providers from the existing
`AssetSource`/`TextureSet`, lays out styled text in font pixels, and emits
`TextQuad` values. World transforms and NBT version differences stay in
`entity-mesh` and `block-entity-details`.

## Architecture Decisions

- New crate `blockscope-text` depends on `blockscope-material` and
  `blockscope-mesh`; it never depends on `render`, `scene`, or the CLI.
- `TextureSet` gains `insert_rgba(width, height, rgba)` for the 1x1 white
  texture used by unihex pixel runs and the 1x1 translucent placeholder. It
  updates `bytes`, transparency, and identity like PNG loading.
- Font providers are loaded through `AssetSource::read`; bitmap PNGs go through
  `TextureSet::load`, unihex ZIPs are parsed in memory.
- `TextRenderer` is mutable and loads fonts on demand; `TextSnapshot` is
  immutable, `Send + Sync`, and owns a cloned `TextureSet`.
- Text-local coordinates are y-down font pixels. Callers apply world
  transforms; italic only shears the top vertices.
- Obfuscated text uses a deterministic `?` replacement. Missing glyphs fall
  back to `?`, then a translucent 1x1 placeholder on the `Translucent` layer.
- TTF and legacy_unicode providers are skipped with diagnostics. Vanilla
  default fonts do not require them.

## Task List

### Phase 1: Crate and Text Model

- [x] Task 1: Scaffold `blockscope-text` and add `TextureSet::insert_rgba`.
- [x] Task 2: Implement text components, style inheritance, and legacy codes.

#### Checkpoint 1: Model

- [x] `cargo test -p blockscope-text` passes.
- [x] `cargo test -p blockscope-material` passes with `insert_rgba`.
- [x] Component tests cover text/extra/translate/styles/legacy codes.

### Phase 2: Fonts and Layout

- [x] Task 3: Load reference/space/bitmap providers and measure glyphs.
- [x] Task 4: Parse unihex providers and emit pixel-run glyphs.
- [x] Task 5: Implement layout, wrapping, alignment, decorations, and quads.
- [x] Task 6: Add `TextSnapshot`, diagnostics, and concurrency tests.

#### Checkpoint 2: Text

- [x] Synthetic fonts cover bitmap/space/unihex/reference.
- [x] Layout covers wrapping, alignment, shadow, bold, italic, underline,
      strikethrough, background, opacity, and missing glyphs.
- [x] Snapshot is `Send + Sync` and performs no IO.

### Phase 3: Integration

- [x] Task 7: Export, document, benchmark optional real jar, run full gate.

#### Checkpoint 3: Complete

- [x] `cargo fmt --all --check` passes.
- [x] `cargo clippy --workspace --all-targets -- -D warnings` passes.
- [x] `cargo test --workspace` passes.
- [x] `cargo xtask check` passes.
- [ ] Human review before starting `item-models`.

## Tasks

### Task 1: Scaffold `blockscope-text` and add `TextureSet::insert_rgba`

**Description:** Add the workspace crate and a raw RGBA texture insertion API.

**Acceptance criteria:**
- [x] `crates/text` is a workspace member and `cargo check -p blockscope-text` passes.
- [x] `TextureSet::insert_rgba` validates dimensions/byte limits, appends a
      texture, updates transparency/identity/bytes, and returns `Option<u16>`.
- [x] Existing PNG loading behavior is unchanged.
- [x] Unit tests cover insertion, limit rejection, and identity changes.

**Verification:**
- [x] `cargo test -p blockscope-material texture::tests`
- [x] `cargo check -p blockscope-text`

**Dependencies:** none  
**Files:** `Cargo.toml`, `crates/text/Cargo.toml`, `crates/text/src/lib.rs`,
`crates/material/src/texture.rs`, `crates/material/tests/texture_insert.rs`  
**Scope:** Medium

### Task 2: Implement text components, style inheritance, and legacy codes

**Description:** Parse JSON/NBT text components into styled runs.

**Acceptance criteria:**
- [x] Supports `text`, `translate`/`fallback`/`with`, `extra`, `color`, `font`,
      `bold`, `italic`, `underlined`, `strikethrough`, `obfuscated`.
- [x] Child styles inherit and override parent styles.
- [x] Legacy `§` colors/styles/reset work inside literal strings.
- [x] `score`/`selector`/`keybind`/`nbt` become empty text + diagnostic.
- [x] `TextComponent::from_json` and `from_nbt` handle String and Compound.

**Verification:**
- [x] `cargo test -p blockscope-text --test text`
- [x] DAMP tests for inheritance, legacy codes, translate, and unsupported types

**Dependencies:** Task 1  
**Files:** `crates/text/src/component.rs`, `crates/text/src/style.rs`,
`crates/text/tests/component.rs`  
**Scope:** Medium

### Task 3: Load reference/space/bitmap providers

**Description:** Implement font JSON expansion and bitmap/space metrics.

**Acceptance criteria:**
- [x] `reference` providers expand once and detect cycles/missing files.
- [x] `space` advances apply and negative values clamp to 0.
- [x] `bitmap` loads PNGs, splits the grid, scans alpha for actual width,
      applies `height`/`ascent`, and computes advance.
- [x] Missing textures and empty slots produce deterministic missing glyphs.
- [x] `uniform`/`jp` filters default to false; `FontOptions` can override.

**Verification:**
- [x] `cargo test -p blockscope-text --test text`
- [x] Synthetic 16x16 and HD bitmap textures

**Dependencies:** Task 1  
**Files:** `crates/text/src/font.rs`, `crates/text/src/bitmap.rs`,
`crates/text/tests/font.rs`  
**Scope:** Large; split reference and bitmap if needed

### Task 4: Parse unihex providers

**Description:** Read unifont ZIPs and produce 16px glyphs.

**Acceptance criteria:**
- [x] Reads root `.hex` files from a ZIP, parses `<codepoint>:<data>`.
- [x] Computes 8/16/24/32 widths and `width/2 + 1` advance.
- [x] Applies `size_overrides` left/right clipping.
- [x] Emits merged row-run quads with a 1x1 white texture and tint.
- [x] Empty `include/unifont.json` is valid.
- [x] Malformed ZIP/lines are diagnostics, not panics.

**Verification:**
- [x] `cargo test -p blockscope-text --test text`
- [x] Synthetic ZIP with wide glyphs and override ranges

**Dependencies:** Tasks 1, 3  
**Files:** `crates/text/src/unihex.rs`, `crates/text/tests/unihex.rs`  
**Scope:** Medium

### Task 5: Implement layout, wrapping, alignment, decorations, and quads

**Description:** Turn styled runs into lines and `TextQuad`s.

**Acceptance criteria:**
- [x] Explicit newlines and word wrapping at `line_width`.
- [x] Left/center/right alignment and line height 9.
- [x] Shadow/bold/italic/underline/strikethrough/opacity/background.
- [x] Text and decoration layers follow `see_through`.
- [x] Missing glyph fallback is deterministic.
- [x] Layout output is deterministic and independent of iteration order.

**Verification:**
- [x] `cargo test -p blockscope-text --test text`
- [x] Deterministic text-quad assertions for ASCII, styles, and wrapping

**Dependencies:** Tasks 2, 3, 4  
**Files:** `crates/text/src/layout.rs`, `crates/text/tests/layout.rs`  
**Scope:** Large; split decorations from wrapping if needed

### Task 6: Add `TextSnapshot`, diagnostics, and concurrency tests

**Description:** Build the immutable snapshot and diagnostic report.

**Acceptance criteria:**
- [x] `snapshot()` clones fonts/textures after all loads.
- [x] `TextSnapshot` is `Send + Sync`, no IO, no locks.
- [x] Diagnostics count fonts, glyphs, missing glyphs/textures, unsupported
      providers/components.
- [x] Concurrent layouts from one snapshot are deterministic.

**Verification:**
- [x] `cargo test -p blockscope-text --test text`
- [x] `cargo test -p blockscope-text --test text concurrent_layouts`

**Dependencies:** Tasks 3-5  
**Files:** `crates/text/src/snapshot.rs`, `crates/text/src/error.rs`,
`crates/text/tests/snapshot.rs`, `crates/text/tests/concurrency.rs`  
**Scope:** Medium

### Task 7: Export, document, real-jar check, full gate

**Description:** Wire the crate, document the contract, and run the full gate.

**Acceptance criteria:**
- [x] Public exports include `TextRenderer`, `TextSnapshot`, `TextComponent`,
      `TextOptions`, `TextLayout`, `TextQuad`, `TextDiagnostics`.
- [x] `docs/text-rendering.md` documents providers, components, layout, quads,
      fallbacks, and snapshot.
- [x] Optional ignored test loads `MINECRAFT_CLIENT_JAR` and checks ASCII,
      accented, and CJK widths.
- [x] `CHANGELOG.md` / `CHANGELOG.en.md` note the text layer.
- [x] `tasks/todo.md` reflects completed tasks.
- [x] No Minecraft assets or real `.litematic` files are added.

**Verification:**
- [x] `cargo fmt --all --check`
- [x] `cargo clippy --workspace --all-targets -- -D warnings`
- [x] `cargo test --workspace`
- [x] `cargo xtask check`
- [x] Optional: `cargo test -p blockscope-text --test real_jar -- --ignored`

**Dependencies:** Tasks 1-6  
**Files:** `crates/text/src/lib.rs`, `docs/text-rendering.md`,
`CHANGELOG.md`, `CHANGELOG.en.md`, `tasks/todo.md`,
`crates/text/tests/real_jar.rs`  
**Scope:** Small

## Risks and Mitigations

| Risk | Impact | Mitigation |
| ---- | ------ | ---------- |
| Bitmap metrics differ from vanilla | Wrong spacing/overlap | Scan alpha like `BitmapProvider`; test against known ASCII widths and real jar |
| Unihex parsing memory/time | Slow font load | Parse ZIP once per font; store compact glyph masks; synthetic and real-jar tests |
| Text quad explosion for CJK | Large meshes | Merge row runs; measure quad counts; cap per layout if needed |
| Obfuscated randomness | Non-deterministic output | Fixed `?` substitution + diagnostic |
| TTF providers in custom packs | Missing glyphs | Explicit diagnostic; TTF is not in vanilla default |
| Font filters | Wrong glyph choice | `FontOptions` defaults false; test uniform/jp variants |
| Text background/layer mismatch | Visual artifacts | Keep background quads in layout; validate in block-entity-details/entity-mesh |
| `TextureSet` identity | Stale GPU atlas | Insert all raw textures before snapshot; test identity change |

## Open Questions

None. The spec defaults were approved: unihex uses pixel runs + 1x1 white
texture, TTF is unsupported in the first release, obfuscated text uses a fixed
`?`, background covers text bounds, and sign/text-display NBT stays outside this
module.

## Parallelization Notes

- Task 1 must land first.
- Task 2 can run alongside Task 3 after Task 1.
- Task 4 needs Task 3.
- Task 5 needs Tasks 2-4.
- Task 6 needs Task 5.
- Task 7 is last.

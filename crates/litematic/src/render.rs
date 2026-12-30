//! Still rendering has no canonical-scene hash or NBT export. Keep the full
//! parser for those callers; only this entry point projects saved records.

use crate::{DecodeLimits, LitematicError, LitematicFile, LitematicLimits};
use blockscope_nbt::{NbtCompound, NbtFilter, NbtValue, decode_filtered};
use std::cell::RefCell;
use std::collections::BTreeSet;

impl LitematicFile {
    /// Decode only render inputs. Do not use this projection for scene hashes.
    pub fn parse_for_render(
        input: &[u8],
        nbt: &DecodeLimits,
        limits: &LitematicLimits,
    ) -> Result<Self, LitematicError> {
        // NBT compounds are unordered. If an inventory precedes its owner ID,
        // skip it first. Replay only if the completed record needs visible slots;
        // remember offsets, never the bytes of an unclassified inventory.
        let visible = Selection {
            full: false,
            compact: limits.compact_layers,
            slots: RefCell::default(),
        };
        let decode = || decode_filtered(input, nbt, Fields::Root(&visible));
        let mut root = decode()?;
        if !visible.slots.borrow().is_empty() {
            drop(root);
            root = decode()?;
        }
        Self::parse_root(root, limits)
    }
}

struct Selection {
    full: bool,
    compact: bool,
    slots: RefCell<BTreeSet<usize>>,
}

pub(crate) fn decode_compact(
    input: &[u8],
    nbt: &DecodeLimits,
) -> Result<blockscope_nbt::NbtRoot, LitematicError> {
    let selection = Selection {
        full: true,
        compact: true,
        slots: RefCell::default(),
    };
    Ok(decode_filtered(input, nbt, Fields::Root(&selection))?)
}

type Visible<'a> = &'a Selection;

#[derive(Clone, Copy)]
enum Fields<'a> {
    Root(Visible<'a>),
    Metadata,
    Regions(Visible<'a>),
    Region(Visible<'a>),
    Palette,
    Tile(Visible<'a>, Option<usize>),
    Book,
    Display,
    Entity,
    Stack,
    LegacyTag,
    LegacyBlock,
    Dye,
    Components,
    Presence,
    All,
}

fn visible_slots(data: &NbtCompound) -> bool {
    match data.get("id") {
        Some(NbtValue::String(id)) => matches!(
            id.as_str(),
            "campfire" | "minecraft:campfire" | "shelf" | "minecraft:shelf"
        ),
        // The mesh dispatcher infers missing IDs from the owning block state.
        _ => true,
    }
}

impl NbtFilter for Fields<'_> {
    fn repetitions(&self, parent: &NbtCompound, name: &str) -> Option<(usize, usize)> {
        let Self::Region(v) = self else { return None };
        if !v.compact || name != "BlockStates" {
            return None;
        }
        // Whole XZ layers are contiguous only at word boundaries. Size and
        // palette are hints: wire order is arbitrary, and the decoder checks
        // both the length and every byte before accepting a repetition.
        let NbtValue::Compound(size) = parent.get("Size")? else {
            return None;
        };
        let dim = |key| {
            usize::try_from(crate::container::number_to_i64(size.get(key)?)?.unsigned_abs()).ok()
        };
        let NbtValue::List(palette) = parent.get("BlockStatePalette")? else {
            return None;
        };
        if !(1..=4).contains(&palette.values.len()) {
            return None;
        }
        let layer = dim("x")?.checked_mul(dim("z")?)?;
        layer.is_multiple_of(32).then_some((layer / 32, dim("y")?))
    }

    fn field(&mut self, parent: &NbtCompound, name: &str, offset: usize) -> Option<Self> {
        use Fields::*;
        Some(match (*self, name) {
            (Root(v), "Regions") => Regions(v),
            (Root(v) | Region(v), _) if v.full => All,
            (Root(_), "Metadata") => Metadata,
            (Root(_), "Version" | "SubVersion" | "MinecraftDataVersion") => All,
            (Metadata, "Origin") => All,
            (Root(_) | Metadata, _) => return None,
            (Regions(v), _) => Region(v),
            (Region(v), "TileEntities") | (Tile(v, _), "TileNBT") => Tile(v, None),
            (Region(_), "Entities") => Entity,
            (Region(_), "BlockStatePalette") => Palette,
            (Palette, "Name" | "Properties") => All,
            (Region(_), "Position" | "Size" | "DataVersion" | "BlockStates") => All,
            (Region(_) | Palette, _) => return None,
            (Tile(v, _), "Items") => {
                if parent.get("id").is_none() && !v.slots.borrow().contains(&offset) {
                    *self = Tile(v, Some(offset));
                    return None;
                }
                if !visible_slots(parent) {
                    return None;
                }
                Stack
            }
            (Tile(..), "Book") => Book,
            (Book, "id" | "Count" | "count") => All,
            (Tile(..), "item") => Stack,
            (Tile(..), "SpawnData" | "spawn_data" | "shared_data") => Display,
            (Display, "entity") => Entity,
            (Display, "display_item") => Stack,
            (
                Tile(..),
                "id"
                | "x"
                | "y"
                | "z"
                | "Pos"
                | "front_text"
                | "back_text"
                | "Text1"
                | "Text2"
                | "Text3"
                | "Text4"
                | "Color"
                | "GlowingText"
                | "Patterns"
                | "patterns"
                | "sherds"
                | "profile"
                | "SkullOwner"
                | "Age"
                | "Levels"
                | "hit_direction"
                | "align_items_to_bottom"
                | "blockState"
                | "facing"
                | "progress"
                | "extending"
                | "source"
                | "data"
                | "errors",
            ) => All,
            (Tile(..) | Book | Display, _) => return None,
            // Entity models bind arbitrary NBT paths. Preserve pose, equipment,
            // attachments and display data, excluding non-visual saved storage.
            (Entity, "Items" | "Inventory" | "EnderItems" | "Offers" | "Brain" | "Recipes") => {
                return None;
            }
            (Entity | Stack, "tag") => LegacyTag,
            (Entity | Stack, "components") => Components,
            (Entity, _) => Entity,
            (Stack, "Slot" | "id" | "count" | "Count") => All,
            (Stack, _) => return None,
            // Legacy stack normalization, equipment dye and special models.
            (LegacyTag, "display") => Dye,
            (Dye, "color") => All,
            (LegacyTag, "BlockEntityTag") => LegacyBlock,
            (LegacyBlock, "Patterns" | "Base" | "sherds") => All,
            (
                LegacyTag,
                "Damage" | "Unbreakable" | "CustomModelData" | "Potion" | "CustomPotionColor"
                | "Explosion" | "Trim" | "BlockStateTag" | "Charged" | "SkullOwner" | "Map",
            ) => All,
            (LegacyTag, "ChargedProjectiles") | (Components, "minecraft:charged_projectiles") => {
                Stack
            }
            // Resource pack predicates can test the presence of a component.
            (
                Components,
                "minecraft:written_book_content"
                | "minecraft:writable_book_content"
                | "minecraft:container"
                | "minecraft:bundle_contents"
                | "minecraft:custom_data",
            ) => Presence,
            (LegacyTag | LegacyBlock | Dye | Presence, _) => return None,
            _ => All,
        })
    }

    fn finish(self, data: &NbtCompound) {
        if let Self::Tile(visible, Some(offset)) = self
            && visible_slots(data)
        {
            visible.slots.borrow_mut().insert(offset);
        }
    }
}

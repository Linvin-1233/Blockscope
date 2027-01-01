//! Still rendering has no canonical-scene hash or NBT export. Keep the full
//! parser for those callers; only this entry point projects saved records.

use crate::{DecodeLimits, LitematicError, LitematicErrorCode, LitematicFile, LitematicLimits};
use blockscope_nbt::EntityInstance;
use blockscope_nbt::{NbtCompound, NbtFilter, NbtTagType, NbtValue, decode_filtered};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

impl LitematicFile {
    /// Decode only render inputs. Do not use this projection for scene hashes.
    pub fn parse_for_render(
        input: &[u8],
        nbt: &DecodeLimits,
        limits: &LitematicLimits,
    ) -> Result<Self, LitematicError> {
        // NBT compounds are unordered. Remember offsets of deferred fields,
        // never the bytes of an unclassified inventory or block array.
        let visible = Selection {
            full: false,
            compact: limits.compact_layers,
            max_ticks: limits.max_pending_ticks,
            state: RefCell::default(),
        };
        let root = visible.decode(input, nbt)?;
        let mut file = Self::parse_root(root, limits)?;
        let mut projection = visible.state.into_inner();
        for region in &mut file.regions {
            if let Some(instances) = projection.instances.remove(&region.name) {
                if instances.len() > limits.max_entities {
                    return Err(LitematicError::new(
                        LitematicErrorCode::ResourceLimit,
                        format!(
                            "region '{}' entities count {} exceeds limit {}",
                            region.name,
                            instances.len(),
                            limits.max_entities
                        ),
                    ));
                }
                region.instances = instances;
            }
        }
        Ok(file)
    }
}

#[derive(Default)]
struct Projection {
    replaying: bool,
    slots: BTreeSet<usize>,
    layers: BTreeMap<usize, Option<(usize, usize)>>,
    tick_error: Option<LitematicError>,
    region: String,
    instances: BTreeMap<String, Vec<EntityInstance>>,
}

struct Selection {
    full: bool,
    compact: bool,
    max_ticks: usize,
    state: RefCell<Projection>,
}

impl Selection {
    fn decode(
        &self,
        input: &[u8],
        nbt: &DecodeLimits,
    ) -> Result<blockscope_nbt::NbtRoot, LitematicError> {
        let decode = || decode_filtered(input, nbt, Fields::Root(self));
        let mut root = decode()?;
        let replay = {
            let state = self.state.borrow();
            !state.slots.is_empty() || !state.layers.is_empty()
        };
        if replay {
            drop(root);
            self.state.borrow_mut().replaying = true;
            root = decode()?;
        }
        if let Some(error) = self.state.borrow_mut().tick_error.take() {
            return Err(error);
        }
        Ok(root)
    }
}

pub(crate) fn decode_compact(
    input: &[u8],
    nbt: &DecodeLimits,
) -> Result<blockscope_nbt::NbtRoot, LitematicError> {
    let selection = Selection {
        full: true,
        compact: true,
        max_ticks: usize::MAX,
        state: RefCell::default(),
    };
    selection.decode(input, nbt)
}

type Visible<'a> = &'a Selection;

#[derive(Clone, Copy)]
enum Fields<'a> {
    Root(Visible<'a>),
    Metadata,
    Regions(Visible<'a>),
    Region(Visible<'a>, Option<usize>),
    Ticks(Visible<'a>, &'static str),
    Check(NbtTagType),
    Palette,
    Tile(Visible<'a>, Option<usize>),
    Book,
    Display,
    EntityList(Visible<'a>),
    Entity,
    Stack,
    LegacyTag,
    LegacyBlock,
    Dye,
    Components,
    Presence,
    Inventory,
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

fn layer_pattern(parent: &NbtCompound) -> Option<(usize, usize)> {
    let NbtValue::Compound(size) = parent.get("Size")? else {
        return None;
    };
    let dim =
        |key| usize::try_from(crate::container::number_to_i64(size.get(key)?)?.unsigned_abs()).ok();
    let NbtValue::List(palette) = parent.get("BlockStatePalette")? else {
        return None;
    };
    if !(1..=4).contains(&palette.values.len()) {
        return None;
    }
    let layer = dim("x")?.checked_mul(dim("z")?)?;
    layer.is_multiple_of(32).then_some((layer / 32, dim("y")?))
}

impl NbtFilter for Fields<'_> {
    fn share_strings(self) -> bool {
        matches!(self, Self::Inventory)
    }

    #[inline]
    fn instance_field(mut self, name: &str) -> Option<Self> {
        use Fields::*;
        match self {
            // Hanging entities use Pos and facing for rendering. Their saved
            // attachment cell must not make each placement a distinct model.
            EntityList(_) if matches!(name, "TileX" | "TileY" | "TileZ") => None,
            EntityList(_) | Entity => match name {
                "Items" | "Inventory" | "EnderItems" | "Offers" | "Brain" | "Recipes" => None,
                "tag" => Some(LegacyTag),
                "components" => Some(Components),
                _ => Some(Entity),
            },
            All => Some(All),
            _ => self.field(&NbtCompound::default(), name, 0),
        }
    }

    fn skip_value(self, tag: NbtTagType) -> bool {
        matches!(self, Self::Check(expected) if tag == expected)
    }

    fn skip_list(self, element: NbtTagType, len: usize) -> bool {
        let Self::Ticks(v, kind) = self else {
            return false;
        };
        let mut state = v.state.borrow_mut();
        if state.tick_error.is_none() {
            state.tick_error = crate::container::validate_list_header(
                element,
                len,
                v.max_ticks,
                LitematicErrorCode::InvalidLitematic,
                LitematicErrorCode::ResourceLimit,
                &format!("region '{}' pending {kind} ticks", state.region),
            )
            .err();
        }
        true
    }

    fn instance_entities(self) -> bool {
        matches!(self, Self::EntityList(_))
    }

    fn instances(self, instances: Vec<EntityInstance>) {
        if let Self::EntityList(v) = self {
            let mut p = v.state.borrow_mut();
            let name = p.region.clone();
            p.instances.insert(name, instances);
        }
    }

    fn defer_long_array(&mut self, parent: &NbtCompound, name: &str, offset: usize) -> bool {
        let Self::Region(v, pending) = self else {
            return false;
        };
        if !v.compact || name != "BlockStates" {
            return false;
        }
        let deferred = parent.get("Size").is_none() || parent.get("BlockStatePalette").is_none();
        *pending = deferred.then_some(offset);
        // Only the last deferred field survives a duplicate key. Earlier
        // occurrences have no layer hint and stay deferred even on replay.
        deferred && !v.state.borrow().layers.contains_key(&offset)
    }

    fn discard_long_array(self, name: &str) -> bool {
        let Self::Region(v, _) = self else {
            return false;
        };
        let state = v.state.borrow();
        v.compact
            && name == "BlockStates"
            && !state.replaying
            && (!state.layers.is_empty() || !state.slots.is_empty())
    }

    fn verified_long_array(self, name: &str) -> bool {
        matches!(self, Self::Region(v, _) if name == "BlockStates" && v.state.borrow().replaying)
    }

    fn repetitions(&self, parent: &NbtCompound, name: &str) -> Option<(usize, usize)> {
        let Self::Region(v, offset) = self else {
            return None;
        };
        if !v.compact || name != "BlockStates" {
            return None;
        }
        match offset {
            Some(offset) => v.state.borrow().layers.get(offset).copied().flatten(),
            None => layer_pattern(parent),
        }
    }

    fn field(&mut self, parent: &NbtCompound, name: &str, offset: usize) -> Option<Self> {
        use Fields::*;
        Some(match (*self, name) {
            (Root(v), "Regions") => {
                v.state.borrow_mut().instances.clear();
                Regions(v)
            }
            (Region(v, _), "TileEntities") if v.full => Tile(v, None),
            (Tile(v, _), "TileNBT") if v.full => Tile(v, None),
            (Tile(v, _), "Items") if v.full => Inventory,
            (Inventory, _) => Inventory,
            (Root(v) | Region(v, _) | Tile(v, _), _) if v.full => All,
            (Root(_), "Metadata") => Metadata,
            (Root(_), "Version" | "SubVersion" | "MinecraftDataVersion") => All,
            (Metadata, "Name" | "Author" | "Description" | "McVersion") => {
                Check(NbtTagType::String)
            }
            (Metadata, "PreviewImageData") => Check(NbtTagType::IntArray),
            (
                Metadata,
                "Origin" | "EnclosingSize" | "TimeCreated" | "TimeModified" | "RegionCount"
                | "TotalVolume" | "TotalBlocks" | "BlockEntityCount" | "BlockTickCount"
                | "McDataVersion",
            ) => All,
            (Root(_) | Metadata, _) => return None,
            (Regions(v), _) => {
                let mut p = v.state.borrow_mut();
                p.region = name.to_owned();
                p.instances.remove(name);
                Region(v, None)
            }
            (Region(v, _), "PendingBlockTicks") => Ticks(v, "block"),
            (Region(v, _), "PendingFluidTicks") => Ticks(v, "fluid"),
            (Region(v, _), "TileEntities") | (Tile(v, _), "TileNBT") => Tile(v, None),
            (Region(v, _), "Entities") => {
                let mut p = v.state.borrow_mut();
                let name = p.region.clone();
                p.instances.remove(&name);
                EntityList(v)
            }
            (EntityList(_) | Entity, _) => return self.instance_field(name),
            (Region(..), "BlockStatePalette") => Palette,
            (Palette, "Name" | "Properties") => All,
            (Region(..), "Position" | "Size" | "DataVersion" | "BlockStates") => All,
            (Region(..) | Palette, _) => return None,
            (Tile(v, _), "Items") => {
                if parent.get("id").is_none() && !v.state.borrow().slots.contains(&offset) {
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
            (Stack, "tag") => LegacyTag,
            (Stack, "components") => Components,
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
        if let Self::Region(v, Some(offset)) = self {
            v.state
                .borrow_mut()
                .layers
                .insert(offset, layer_pattern(data));
        }
        if let Self::Tile(visible, Some(offset)) = self
            && visible_slots(data)
        {
            visible.state.borrow_mut().slots.insert(offset);
        }
    }
}

//! Still rendering has no canonical-scene hash or NBT export. Keep the full
//! parser for those callers; only this entry point projects saved records.

use crate::{DecodeLimits, LitematicError, LitematicFile, LitematicLimits};
use blockscope_nbt::EntityInstance;
use blockscope_nbt::{NbtCompound, NbtFilter, NbtValue, decode_filtered};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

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
        let visible = RefCell::new(Projection::default());
        let decode = || decode_filtered(input, nbt, Fields::Root(&visible));
        let mut root = decode()?;
        if !visible.borrow().slots.is_empty() {
            drop(root);
            visible.borrow_mut().instances.clear();
            root = decode()?;
        }
        let mut file = Self::parse_root(root, limits)?;
        let mut projection = visible.into_inner();
        for region in &mut file.regions {
            if let Some(instances) = projection.instances.remove(&region.name) {
                if instances.len() > limits.max_entities {
                    return Err(LitematicError::new(
                        crate::LitematicErrorCode::ResourceLimit,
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
    slots: BTreeSet<usize>,
    region: String,
    instances: BTreeMap<String, Vec<EntityInstance>>,
}
type Visible<'a> = &'a RefCell<Projection>;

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
    EntityList(Visible<'a>),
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
    fn instance_entities(self) -> bool {
        matches!(self, Self::EntityList(_))
    }

    fn instances(self, instances: Vec<EntityInstance>) {
        if let Self::EntityList(v) = self {
            let mut p = v.borrow_mut();
            let name = p.region.clone();
            p.instances.insert(name, instances);
        }
    }

    fn field(&mut self, parent: &NbtCompound, name: &str, offset: usize) -> Option<Self> {
        use Fields::*;
        Some(match (*self, name) {
            (Root(v), "Regions") => {
                v.borrow_mut().instances.clear();
                Regions(v)
            }
            (Root(_), "Metadata") => Metadata,
            (Root(_), "Version" | "SubVersion" | "MinecraftDataVersion") => All,
            (Metadata, "Origin") => All,
            (Root(_) | Metadata, _) => return None,
            (Regions(v), _) => {
                let mut p = v.borrow_mut();
                p.region = name.to_owned();
                p.instances.remove(name);
                Region(v)
            }
            (Region(v), "TileEntities") | (Tile(v, _), "TileNBT") => Tile(v, None),
            (Region(v), "Entities") => {
                let mut p = v.borrow_mut();
                let name = p.region.clone();
                p.instances.remove(&name);
                EntityList(v)
            }
            (EntityList(_), _) => return Entity.field(parent, name, offset),
            (Region(_), "BlockStatePalette") => Palette,
            (Palette, "Name" | "Properties") => All,
            (Region(_), "Position" | "Size" | "DataVersion" | "BlockStates") => All,
            (Region(_) | Palette, _) => return None,
            (Tile(v, _), "Items") => {
                if parent.get("id").is_none() && !v.borrow().slots.contains(&offset) {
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
            visible.borrow_mut().slots.insert(offset);
        }
    }
}

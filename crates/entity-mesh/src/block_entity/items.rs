use super::*;
use crate::item_cluster::{copy_count, depth_stack_step, first_z, seeded_stack_offsets};
use blockscope_item::{ItemDisplayContext, ItemMeshKind, ItemRenderContext};

pub(super) struct VisibleItem {
    pub stack: ItemStack,
    pub slot: usize,
    pub context: ItemDisplayContext,
}
pub(super) fn nonempty(value: &NbtValue, version: i32) -> Option<ItemStack> {
    nonempty_with_reads(value, version, |_| {})
}
fn nonempty_with_reads(
    value: &NbtValue,
    version: i32,
    mut read: impl FnMut(&str),
) -> Option<ItemStack> {
    let data = compound(Some(value))?;
    let count = data
        .get("count")
        .map(|v| ("count", v))
        .or_else(|| data.get("Count").map(|v| ("Count", v)));
    if let Some((key, value)) = count
        && let Some(n) = integer(Some(value))
    {
        read(key);
        if n <= 0 {
            return None;
        }
    }
    let stack = ItemStack::from_nbt(value, version)?;
    read("id");
    (stack.id != "minecraft:air" && stack.id != "air").then_some(stack)
}
pub(super) fn visible_items(
    state: &BlockStateKey,
    data: &NbtCompound,
    version: i32,
) -> Vec<VisibleItem> {
    visible_items_with_reads(state, data, version, |_| {})
}
pub(super) fn visible_items_with_reads(
    state: &BlockStateKey,
    data: &NbtCompound,
    version: i32,
    mut read: impl FnMut(std::fmt::Arguments<'_>),
) -> Vec<VisibleItem> {
    if state.name.contains(':') && !state.name.starts_with("minecraft:") {
        return Vec::new();
    }
    let n = name(state);
    let slots = if matches!(n, "campfire" | "soul_campfire") {
        4
    } else if n.ends_with("_shelf") {
        3
    } else {
        0
    };
    if slots != 0 {
        let mut saved: Vec<Option<ItemStack>> = vec![None; slots];
        if let Some(NbtValue::List(list)) = data.get("Items") {
            for (index, value) in list.values.iter().enumerate() {
                let mut field = |key: &str| read(format_args!("Items[{index}].{key}"));
                let Some(slot) = compound(Some(value))
                    .map(|d| {
                        integer(d.get("Slot"))
                            .inspect(|_| field("Slot"))
                            .unwrap_or(0)
                    })
                    .and_then(|n| usize::try_from(n).ok())
                    .filter(|n| *n < slots)
                else {
                    continue;
                };
                saved[slot] = nonempty_with_reads(value, version, field);
            }
        }
        let context = if slots == 3 {
            ItemDisplayContext::OnShelf
        } else {
            ItemDisplayContext::Fixed
        };
        return saved
            .into_iter()
            .enumerate()
            .filter_map(|(slot, stack)| {
                stack.map(|stack| VisibleItem {
                    stack,
                    slot,
                    context,
                })
            })
            .collect();
    }
    if n == "vault" {
        if version < 3837 {
            return Vec::new();
        }
        let value = compound(data.get("shared_data")).and_then(|d| d.get("display_item"));
        return value
            .and_then(|v| {
                nonempty_with_reads(v, version, |key| {
                    read(format_args!("shared_data.display_item.{key}"))
                })
            })
            .map(|stack| {
                vec![VisibleItem {
                    stack,
                    slot: 0,
                    context: ItemDisplayContext::Ground,
                }]
            })
            .unwrap_or_default();
    }
    // Brush progress and hit direction are runtime-only in older versions. Never
    // infer them from invented NBT fields or reveal a buried loot inventory.
    if matches!(n, "suspicious_sand" | "suspicious_gravel")
        && state
            .properties
            .get("dusted")
            .and_then(|v| v.parse::<u8>().ok())
            .is_some_and(|n| (1..=3).contains(&n))
        && brush_direction(data).is_some()
    {
        read(format_args!("hit_direction"));
        return data
            .get("item")
            .and_then(|v| nonempty_with_reads(v, version, |key| read(format_args!("item.{key}"))))
            .map(|stack| {
                vec![VisibleItem {
                    stack,
                    slot: 0,
                    context: ItemDisplayContext::Fixed,
                }]
            })
            .unwrap_or_default();
    }
    Vec::new()
}
pub(super) fn emit<E: From<EntityMeshError>>(
    output: &mut DetailOutput,
    textures: &mut TextureSet,
    items: &ItemSnapshot,
    state: &BlockStateKey,
    data: &NbtCompound,
    version: i32,
    mut submit: impl FnMut(&TextureSet, EntityQuad) -> Result<(), E>,
) -> Result<(), E> {
    let mut remap = BTreeMap::new();
    if (matches!(name(state), "campfire" | "soul_campfire") || name(state).ends_with("_shelf"))
        && data
            .get("Items")
            .is_some_and(|v| !matches!(v, NbtValue::List(_)))
    {
        output.diagnostic(INVALID_STATE, "Items: expected a saved visible-slot list");
    }
    for item in visible_items(state, data, version) {
        let context = ItemRenderContext::for_stack(&item.stack, item.context);
        let mesh = items.resolve(&item.stack, version, &context);
        if mesh.kind == ItemMeshKind::Missing {
            output.diagnostic(
                MISSING_ITEM,
                format!("visible slot {}: item model unavailable", item.slot),
            );
            continue;
        }
        if mesh.kind == ItemMeshKind::Empty {
            continue;
        }
        if mesh.has_unresolved_special() {
            output.diagnostic(
                MISSING_SPECIAL,
                format!(
                    "visible slot {}: item special handler unavailable",
                    item.slot
                ),
            );
            continue;
        }
        let transform = item_transform(state, data, item.slot, mesh.bounds);
        let vault = name(state) == "vault";
        let copies = if vault {
            copy_count(item.stack.count)
        } else {
            1
        };
        let depth = mesh.bounds[5] - mesh.bounds[2];
        let seeded = if vault && copies > 1 {
            seeded_stack_offsets(items, &item.stack, &context, version, depth)
        } else {
            None
        };
        if copies > 1 && seeded.is_none() {
            output.diagnostic(MISSING_CONTEXT, "shared_data.display_item.count: primary item is visible; exact offsets require verified item model and seed context for this version");
        }
        if !output.visible {
            continue;
        }
        // Without context, retain just the first copy, including its centered Z offset.
        let fallback = seeded.is_none().then(|| {
            [
                0.0,
                0.0,
                f64::from(first_z(copies, depth_stack_step(depth))),
            ]
        });
        // Reuse the resolved model for each copy without buffering placed faces.
        for offset in fallback.into_iter().chain(seeded.into_iter().flatten()) {
            let copy_transform = Transform::translation(offset).then(transform);
            for model_quad in &mesh.quads {
                let mut q = EntityQuad::from_model_quad(model_quad, 1.0, RenderLayer::Opaque);
                q.texture = copy_texture(textures, items.textures(), q.texture, &mut remap)?;
                q.transform(copy_transform);
                submit(textures, q)?;
            }
        }
    }
    if matches!(name(state), "suspicious_sand" | "suspicious_gravel")
        && state.properties.get("dusted").is_some_and(|s| s != "0")
        && brush_direction(data).is_none()
    {
        output.diagnostic(MISSING_CONTEXT, "hit_direction: brushing face is not present in the saved state; buried item remains hidden");
    }
    Ok(())
}
fn brush_direction(data: &NbtCompound) -> Option<&str> {
    Some(match integer(data.get("hit_direction"))? {
        0 => "down",
        1 => "up",
        2 => "north",
        3 => "south",
        4 => "west",
        5 => "east",
        _ => return None,
    })
}
fn item_transform(
    state: &BlockStateKey,
    data: &NbtCompound,
    slot: usize,
    bounds: [f32; 6],
) -> Transform {
    let n = name(state);
    if matches!(n, "campfire" | "soul_campfire") {
        // 26.2 CampfireRenderer.submit; identical fixed-context attachment in 1.20.
        let yaw = -(facing(state) + slot as f64 * 90.0) % 360.0;
        return Transform::scale([0.375; 3])
            .then(Transform::translation([-0.3125, -0.3125, 0.0]))
            .then(Transform::rotation_x(90.0))
            .then(Transform::rotation_y(yaw))
            .then(Transform::translation([0.5, 0.44921875, 0.5]));
    }
    if n.ends_with("_shelf") {
        let min_y = f64::from(bounds[1]);
        let max_y = f64::from(bounds[4]);
        let bottom = integer(data.get("align_items_to_bottom")).is_some_and(|v| v != 0);
        let y = if min_y.is_finite() {
            if bottom {
                -min_y
            } else {
                -(min_y + max_y) / 2.0
            }
        } else {
            0.0
        };
        return Transform::translation([0.0, y, 0.0])
            .then(Transform::scale([0.25; 3]))
            .then(Transform::translation([
                (slot as f64 - 1.0) * 0.3125,
                if bottom { -0.25 } else { 0.0 },
                -0.25,
            ]))
            .then(Transform::rotation_y(-facing(state)))
            .then(Transform::translation([0.5; 3]));
    }
    if matches!(n, "suspicious_sand" | "suspicious_gravel") {
        let dust = state
            .properties
            .get("dusted")
            .and_then(|s| s.parse::<f64>().ok())
            .unwrap_or(0.0)
            * 0.075;
        let direction = brush_direction(data).unwrap_or("north");
        let mut p = [0.5, 0.5, 0.5];
        match direction {
            "east" => p[0] = 0.73 + dust,
            "west" => p[0] = 0.25 - dust,
            "up" => p[1] += 0.25 + dust,
            "down" => p[1] += -0.23 - dust,
            "north" => p[2] = 0.25 - dust,
            "south" => p[2] = 0.73 + dust,
            _ => (),
        }
        return Transform::scale([0.5; 3])
            .then(Transform::rotation_y(
                if matches!(direction, "east" | "west") {
                    176.0
                } else {
                    86.0
                },
            ))
            .then(Transform::translation(p));
    }
    // The vault's client spin is not persisted; the explicit static phase is 0.
    Transform::translation([0.5, 0.4, 0.5])
}

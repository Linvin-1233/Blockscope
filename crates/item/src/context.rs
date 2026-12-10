use blockscope_material::ItemDisplayContext;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Dimension {
    #[default]
    Overworld,
    Nether,
    End,
}

impl Dimension {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Overworld => "overworld",
            Self::Nether => "the_nether",
            Self::End => "the_end",
        }
    }
}

/// Context used to select item model branches and display transforms.
#[derive(Debug, Clone, PartialEq)]
pub struct ItemRenderContext {
    pub display_context: ItemDisplayContext,
    pub using_item: bool,
    pub use_ticks: u32,
    pub pull: f32,
    pub charged: bool,
    pub charged_firework: bool,
    pub broken: bool,
    pub time: f32,
    pub dimension: Dimension,
    pub local_time: Option<String>,
    pub compass_angle: f32,
    pub bundle_selected: bool,
    pub holder_type: Option<String>,
}

impl Default for ItemRenderContext {
    fn default() -> Self {
        Self {
            display_context: ItemDisplayContext::Fixed,
            using_item: false,
            use_ticks: 0,
            pull: 0.0,
            charged: false,
            charged_firework: false,
            broken: false,
            time: 0.0,
            dimension: Dimension::Overworld,
            local_time: None,
            compass_angle: 0.0,
            bundle_selected: false,
            holder_type: None,
        }
    }
}

impl ItemRenderContext {
    /// Resolve saved item state without inventing a transient use/charge animation.
    pub fn for_stack(stack: &crate::ItemStack, display_context: ItemDisplayContext) -> Self {
        use blockscope_nbt::NbtValue;
        let projectiles = match stack.component("minecraft:charged_projectiles") {
            Some(NbtValue::List(list)) => list.values.as_slice(),
            _ => &[],
        };
        let legacy_charged = stack.legacy_tag.as_ref().and_then(|tag| tag.get("Charged"));
        let charged = match legacy_charged {
            Some(NbtValue::Byte(value)) => *value != 0,
            Some(_) => false,
            None => !projectiles.is_empty(),
        };
        let charged_firework = charged
            && projectiles.iter().any(|value| {
                matches!(value,
            NbtValue::Compound(item) if matches!(item.get("id"),
                Some(NbtValue::String(id)) if id == "minecraft:firework_rocket"))
            });
        Self {
            display_context,
            charged,
            charged_firework,
            ..Self::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use blockscope_nbt::{NbtCompound, NbtList, NbtTagType, NbtValue};

    #[test]
    fn saved_charge_sets_arrow_or_rocket_without_starting_use_animation() {
        for modern in [false, true] {
            for projectile in [
                None,
                Some("minecraft:arrow"),
                Some("minecraft:firework_rocket"),
            ] {
                let mut data = NbtCompound::default();
                data.insert("id".into(), NbtValue::String("minecraft:crossbow".into()));
                if let Some(id) = projectile {
                    let mut item = NbtCompound::default();
                    item.insert("id".into(), NbtValue::String(id.into()));
                    let mut charge = NbtCompound::default();
                    charge.insert(
                        if modern {
                            "minecraft:charged_projectiles"
                        } else {
                            "ChargedProjectiles"
                        }
                        .into(),
                        NbtValue::List(NbtList::new(
                            NbtTagType::Compound,
                            vec![NbtValue::Compound(item)],
                        )),
                    );
                    if !modern {
                        charge.insert("Charged".into(), NbtValue::Byte(1));
                    }
                    data.insert(
                        if modern { "components" } else { "tag" }.into(),
                        NbtValue::Compound(charge),
                    );
                }
                let stack = crate::ItemStack::from_compound(&data).unwrap();
                let context =
                    ItemRenderContext::for_stack(&stack, ItemDisplayContext::ThirdPersonRightHand);
                assert_eq!(context.charged, projectile.is_some());
                assert_eq!(
                    context.charged_firework,
                    projectile == Some("minecraft:firework_rocket")
                );
                assert!(!context.using_item);
                assert_eq!(context.use_ticks, 0);
                assert_eq!(context.pull, 0.0);
            }
        }
    }
}

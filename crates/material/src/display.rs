use serde::Deserialize;

/// Item render contexts used by model display transforms.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ItemDisplayContext {
    None,
    ThirdPersonLeftHand,
    ThirdPersonRightHand,
    FirstPersonLeftHand,
    FirstPersonRightHand,
    Head,
    Gui,
    Ground,
    Fixed,
    OnShelf,
}

impl ItemDisplayContext {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::ThirdPersonLeftHand => "thirdperson_lefthand",
            Self::ThirdPersonRightHand => "thirdperson_righthand",
            Self::FirstPersonLeftHand => "firstperson_lefthand",
            Self::FirstPersonRightHand => "firstperson_righthand",
            Self::Head => "head",
            Self::Gui => "gui",
            Self::Ground => "ground",
            Self::Fixed => "fixed",
            Self::OnShelf => "on_shelf",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        let value = value.strip_prefix("minecraft:").unwrap_or(value);
        Some(match value {
            "none" => Self::None,
            "thirdperson_lefthand" => Self::ThirdPersonLeftHand,
            "thirdperson_righthand" => Self::ThirdPersonRightHand,
            "firstperson_lefthand" => Self::FirstPersonLeftHand,
            "firstperson_righthand" => Self::FirstPersonRightHand,
            "head" => Self::Head,
            "gui" => Self::Gui,
            "ground" => Self::Ground,
            "fixed" => Self::Fixed,
            "on_shelf" => Self::OnShelf,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ItemTransform {
    #[serde(default)]
    pub rotation: [f32; 3],
    #[serde(default)]
    pub translation: [f32; 3],
    #[serde(default = "unit_scale")]
    pub scale: [f32; 3],
}

impl Default for ItemTransform {
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl ItemTransform {
    pub const IDENTITY: Self = Self {
        rotation: [0.0; 3],
        translation: [0.0; 3],
        scale: [1.0; 3],
    };

    pub fn is_identity(&self) -> bool {
        *self == Self::IDENTITY
    }
}

/// Display transforms inherited through a model parent chain.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
pub struct ItemTransforms {
    #[serde(default, rename = "thirdperson_lefthand")]
    pub third_person_left_hand: Option<ItemTransform>,
    #[serde(default, rename = "thirdperson_righthand")]
    pub third_person_right_hand: Option<ItemTransform>,
    #[serde(default, rename = "firstperson_lefthand")]
    pub first_person_left_hand: Option<ItemTransform>,
    #[serde(default, rename = "firstperson_righthand")]
    pub first_person_right_hand: Option<ItemTransform>,
    #[serde(default)]
    pub head: Option<ItemTransform>,
    #[serde(default)]
    pub gui: Option<ItemTransform>,
    #[serde(default)]
    pub ground: Option<ItemTransform>,
    #[serde(default)]
    pub fixed: Option<ItemTransform>,
    #[serde(default, rename = "on_shelf")]
    pub on_shelf: Option<ItemTransform>,
}

impl ItemTransforms {
    pub fn get(&self, context: ItemDisplayContext) -> Option<ItemTransform> {
        match context {
            ItemDisplayContext::None => None,
            ItemDisplayContext::ThirdPersonLeftHand => self.third_person_left_hand,
            ItemDisplayContext::ThirdPersonRightHand => self.third_person_right_hand,
            ItemDisplayContext::FirstPersonLeftHand => self.first_person_left_hand,
            ItemDisplayContext::FirstPersonRightHand => self.first_person_right_hand,
            ItemDisplayContext::Head => self.head,
            ItemDisplayContext::Gui => self.gui,
            ItemDisplayContext::Ground => self.ground,
            ItemDisplayContext::Fixed => self.fixed,
            ItemDisplayContext::OnShelf => self.on_shelf.or(self.fixed),
        }
    }

    /// Child display entries replace parent entries for the same context.
    pub fn merge_from(&mut self, child: &Self) {
        merge(
            &mut self.third_person_left_hand,
            child.third_person_left_hand,
        );
        merge(
            &mut self.third_person_right_hand,
            child.third_person_right_hand,
        );
        merge(
            &mut self.first_person_left_hand,
            child.first_person_left_hand,
        );
        merge(
            &mut self.first_person_right_hand,
            child.first_person_right_hand,
        );
        merge(&mut self.head, child.head);
        merge(&mut self.gui, child.gui);
        merge(&mut self.ground, child.ground);
        merge(&mut self.fixed, child.fixed);
        merge(&mut self.on_shelf, child.on_shelf);
    }
}

fn merge(target: &mut Option<ItemTransform>, child: Option<ItemTransform>) {
    if child.is_some() {
        *target = child;
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GuiLight {
    #[default]
    Side,
    Front,
}

fn unit_scale() -> [f32; 3] {
    [1.0; 3]
}

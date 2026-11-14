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

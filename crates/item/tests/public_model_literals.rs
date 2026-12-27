use blockscope_item::{GeometryModel, ItemMeshKind, ItemModel, SpecialItemModel, Transform};
use blockscope_material::{GuiLight, ItemTransforms};

#[test]
fn caller_can_construct_and_match_public_item_models() {
    let geometry = GeometryModel {
        quads: Vec::new(),
        display: ItemTransforms::default(),
        gui_light: GuiLight::Side,
        kind: ItemMeshKind::Cuboid,
        transformation: Transform::IDENTITY,
    };
    let special = SpecialItemModel {
        kind: "chest".into(),
        base: None,
        options: Default::default(),
        display: ItemTransforms::default(),
        gui_light: GuiLight::Side,
        transformation: Transform::IDENTITY,
    };

    fn name(model: ItemModel) -> &'static str {
        match model {
            ItemModel::Geometry(_) => "geometry",
            ItemModel::Composite(_) => "composite",
            ItemModel::LegacySelect(_) => "legacy select",
            ItemModel::Select(_) => "select",
            ItemModel::Range(_) => "range",
            ItemModel::Condition(_) => "condition",
            ItemModel::Special(_) => "special",
            ItemModel::Empty => "empty",
            ItemModel::Missing => "missing",
        }
    }

    assert_eq!(name(ItemModel::Geometry(geometry)), "geometry");
    assert_eq!(name(ItemModel::Special(special)), "special");
}

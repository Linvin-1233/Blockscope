use blockscope_item::{
    SPECIAL_ITEM_KINDS, SpecialItemHandlers, is_known_special_kind, special_kind_available,
};

#[test]
fn handler_registry_reports_missing_kinds() {
    let mut handlers = SpecialItemHandlers::default();
    assert_eq!(handlers.missing().len(), SPECIAL_ITEM_KINDS.len());
    handlers.register("chest");
    assert!(handlers.is_registered("chest"));
    assert!(!handlers.missing().contains(&"chest"));
    assert!(handlers.missing().contains(&"banner"));
}

#[test]
fn special_kinds_follow_version_windows() {
    assert!(special_kind_available("bed", 4189));
    assert!(special_kind_available("bed", 4786));
    assert!(!special_kind_available("bed", 4903));
    assert!(!special_kind_available("standing_sign", 4903));
    assert!(special_kind_available("bell", 4786));
    assert!(!special_kind_available("bell", 4671));
    assert!(special_kind_available("copper_golem_statue", 4554));
    assert!(special_kind_available("player_head", 4435));
    assert!(!special_kind_available("player_head", 4325));
    assert!(special_kind_available("chest", 3463));
    assert!(!special_kind_available("bell", 3463));
}

#[test]
fn kinds_are_stable_and_unique() {
    let mut kinds = SPECIAL_ITEM_KINDS.to_vec();
    kinds.sort_unstable();
    kinds.dedup();
    assert_eq!(kinds.len(), SPECIAL_ITEM_KINDS.len());
    assert!(is_known_special_kind("bundle/selected_item"));
    assert!(!is_known_special_kind("not_a_kind"));
}

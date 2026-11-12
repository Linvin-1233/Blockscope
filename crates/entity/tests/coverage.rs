use blockscope_entity::EntityCatalog;
use std::collections::BTreeSet;

#[test]
fn builtin_coverage_reports_unreviewed_entries_and_missing_handlers() {
    let catalog = EntityCatalog::builtin().unwrap();
    let report = catalog.coverage();

    assert!(report.entity_count > 0);
    assert!(report.variant_count > 0);
    assert!(report.family_count > 0);
    assert!(!report.unreviewed.is_empty());
    assert!(report.special_handlers.contains("leash_knot"));
    assert!(report.missing_handlers.contains(&"leash_knot".to_string()));
    assert!(!report.is_complete());
}

#[test]
fn registered_handlers_clear_only_the_handler_gap() {
    let catalog = EntityCatalog::builtin().unwrap();
    let mut handlers = BTreeSet::new();
    handlers.insert("leash_knot".to_string());

    let report = catalog.coverage_with_handlers(&handlers);

    assert!(report.missing_handlers.is_empty());
    assert!(!report.is_complete());
}

use blockscope_entity::EntityCatalog;
use std::collections::BTreeSet;

#[test]
fn builtin_coverage_reports_unreviewed_entries_without_special_handlers() {
    let catalog = EntityCatalog::builtin().unwrap();
    let report = catalog.coverage();

    assert!(report.entity_count > 0);
    assert!(report.variant_count > 0);
    assert!(report.family_count > 0);
    assert!(!report.unreviewed.is_empty());
    assert!(report.special_handlers.is_empty());
    assert!(report.missing_handlers.is_empty());
    assert!(!report.is_complete());
}

#[test]
fn an_empty_handler_set_does_not_clear_unreviewed_entries() {
    let catalog = EntityCatalog::builtin().unwrap();
    let report = catalog.coverage_with_handlers(&BTreeSet::new());

    assert!(report.missing_handlers.is_empty());
    assert!(!report.is_complete());
}

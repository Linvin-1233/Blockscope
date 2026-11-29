use blockscope_entity::EntityCatalog;

#[test]
fn builtin_catalog_loads() {
    let catalog = EntityCatalog::builtin().expect("builtin catalog must load");
    assert!(catalog.entity_types().count() > 0);
    assert!(catalog.families().count() > 0);
    assert!(!catalog.versions().is_empty());
}

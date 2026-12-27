use super::*;

fn effect_set(gateway: bool) -> (TextureSet, u16) {
    let mut set = TextureSet::new();
    let sky = set.insert_rgba(1, 1, vec![23, 45, 67, 0]).unwrap();
    let portal = set.insert_rgba(1, 1, vec![89, 101, 123, 0]).unwrap();
    let effect = set.insert_portal_effect(sky, portal, gateway).unwrap();
    (set, effect)
}

#[test]
fn portal_effect_clones_and_remaps_without_copying_pixels() {
    let (source, id) = effect_set(true);
    let original = source.portal_effect(id).unwrap();
    assert_eq!(original.layers, 16);
    assert!(!source.has_transparency(id));
    assert!(
        source
            .sample(id, [0.2, 0.3], TextureFilter::Nearest)
            .is_none()
    );
    let clone = source.clone();
    assert!(std::ptr::eq(
        original.sky,
        clone.portal_effect(id).unwrap().sky
    ));
    assert!(std::ptr::eq(
        original.portal,
        clone.portal_effect(id).unwrap().portal
    ));
    let mut merged = TextureSet::new();
    merged.insert_rgba(1, 1, vec![255; 4]).unwrap();
    let offset = merged.append(&source).unwrap();
    let remapped = merged.portal_effect(id + offset).unwrap();
    assert!(std::ptr::eq(original.sky, remapped.sky));
    assert!(std::ptr::eq(original.portal, remapped.portal));
    assert_eq!(merged.bytes(), 12);
    let mut isolated = TextureSet::new();
    let imported = isolated.append_texture(&source, id).unwrap();
    let imported_effect = isolated.portal_effect(imported).unwrap();
    assert!(std::ptr::eq(original.portal, imported_effect.portal));
    assert_eq!(isolated.bytes(), 8);
    assert_eq!(isolated.append_texture(&source, id), Some(imported));
    assert_eq!(isolated.bytes(), 8);
    assert_eq!(isolated.len(), 3);
}

#[test]
fn portal_and_gateway_keep_distinct_effect_ids() {
    let (mut textures, portal) = effect_set(false);
    let gateway = textures.insert_portal_effect(0, 1, true).unwrap();
    assert_ne!(portal, gateway);
    assert_eq!(textures.portal_effect(portal).unwrap().layers, 15);
    assert_eq!(textures.portal_effect(gateway).unwrap().layers, 16);
    assert_eq!(textures.insert_portal_effect(0, 1, false), Some(portal));
    assert_eq!(textures.bytes(), 8);
    assert!(textures.insert_portal_effect(portal, 1, false).is_none());
}

#[test]
fn missing_portal_resources_are_diagnosed_without_synthetic_images() {
    let source = AssetSource::new();
    let mut textures = TextureSet::for_source(&source);
    let error = textures.load_portal_effect(&source, false).unwrap_err();
    assert_eq!(error.code, crate::MaterialErrorCode::AssetReadFailed);
    assert!(error.message.contains("end_sky"));
    assert!(!textures.has_effects());
    assert!(textures.is_empty());
    assert_eq!(textures.missing_paths(), &["environment/end_sky"]);
}

#[test]
fn generated_portal_inputs_respect_shared_request_quota() {
    let source = AssetSource::new();
    let scope = source.texture_budget_scope(7);
    let mut textures = TextureSet::for_source(&source);
    let sky = textures.insert_rgba(1, 1, vec![255; 4]).unwrap();
    assert!(textures.insert_rgba(1, 1, vec![255; 4]).is_none());
    assert!(textures.insert_portal_effect(sky, sky, false).is_none());
    assert_eq!(
        scope.check().unwrap_err().code,
        crate::MaterialErrorCode::AssetLimit
    );
    assert!(!textures.has_effects());
}

#[test]
fn portal_effect_never_uses_the_untextured_geometry_sentinel() {
    let mut input = TextureSet::new();
    input.insert_rgba(1, 1, vec![255; 4]).unwrap();
    let mut full = TextureSet::new();
    for _ in 0..blockscope_mesh::NO_TEXTURE {
        full.append(&input).unwrap();
    }
    assert!(full.insert_portal_effect(0, 0, false).is_none());
    assert!(!full.has_effects());
}

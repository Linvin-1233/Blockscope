use super::*;

#[derive(Debug, Clone)]
pub(super) enum Family {
    Loaded(Arc<ModelFamily>),
    Bundled(Arc<File>, usize),
}

#[derive(Debug)]
pub(super) struct File {
    json: &'static str,
    models: OnceLock<Vec<Arc<ModelFamily>>>,
}

impl Family {
    pub(super) fn model(&self) -> &Arc<ModelFamily> {
        match self {
            Self::Loaded(model) => model,
            Self::Bundled(file, index) => &file.models.get_or_init(|| {
                let parsed: ModelFile<ModelFamily> = serde_json::from_str(file.json)
                    .expect("bundled models are validated by the catalog test");
                parsed.families.into_iter().map(Arc::new).collect()
            })[*index],
        }
    }
}

pub(super) fn load(
    custom: Option<&[&str]>,
) -> Result<BTreeMap<String, Family>, EntityCatalogError> {
    #[derive(Deserialize)]
    struct Name {
        id: String,
    }
    let mut families = BTreeMap::new();
    let mut insert = |id: String, family| match families.entry(id) {
        std::collections::btree_map::Entry::Vacant(slot) => {
            slot.insert(family);
            Ok(())
        }
        std::collections::btree_map::Entry::Occupied(slot) => Err(EntityCatalogError::new(
            EntityCatalogErrorCode::DuplicateModelFamily,
            format!("model family '{}' appears more than once", slot.key()),
        )),
    };
    if let Some(files) = custom {
        for (index, json) in files.iter().enumerate() {
            let label = format!("model file {index}");
            let file: ModelFile<ModelFamily> = parse_json(json, &label)?;
            check_schema(file.schema_version, &label)?;
            for family in file.families {
                validate_family(&family)?;
                insert(family.id.clone(), Family::Loaded(Arc::new(family)))?;
            }
        }
    } else {
        for (index, &json) in MODEL_FILES.iter().enumerate() {
            let label = format!("model file {index}");
            let names: ModelFile<Name> = parse_json(json, &label)?;
            check_schema(names.schema_version, &label)?;
            let file = Arc::new(File {
                json,
                models: OnceLock::new(),
            });
            for (i, name) in names.families.into_iter().enumerate() {
                insert(name.id, Family::Bundled(file.clone(), i))?;
            }
        }
    }
    Ok(families)
}

#[test]
fn bundled_catalog_matches_fully_validated_json() {
    let expected = EntityCatalog::from_json(VERSIONS_JSON, ENTITY_FILES, MODEL_FILES).unwrap();
    let actual = EntityCatalog::load(VERSIONS_JSON, ENTITY_FILES, None).unwrap();
    assert!(actual.families.values().all(|family| matches!(family,
        Family::Bundled(file, _) if file.models.get().is_none()
    )));
    assert!(actual.entity_types().eq(expected.entity_types()));
    assert!(actual.families().eq(expected.families()));
}

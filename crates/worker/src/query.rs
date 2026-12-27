use blockscope_entity_mesh::EntityContentOptions;
use serde::{Deserialize, Deserializer, de};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum ResponseFormat {
    #[default]
    Png,
    Report,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct QueryOptions {
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub supersample: Option<u32>,
    pub yaw: Option<f32>,
    pub elevation: Option<f32>,
    pub background: Option<String>,
    pub lighting: Option<String>,
    #[serde(default, deserialize_with = "query_bool")]
    pub include_entities: Option<bool>,
    #[serde(default, deserialize_with = "query_bool")]
    pub include_block_entity_details: Option<bool>,
    pub format: Option<ResponseFormat>,
}

impl QueryOptions {
    pub fn content(&self) -> EntityContentOptions {
        EntityContentOptions {
            include_entities: self.include_entities.unwrap_or(true),
            include_block_entity_details: self.include_block_entity_details.unwrap_or(true),
        }
    }
}

// Query values are strings. Do not interpret typos, empty values or 0/1 as a
// disabled layer: a successful response must describe exactly what was asked.
fn query_bool<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<bool>, D::Error> {
    let value = String::deserialize(deserializer)?;
    match value.as_str() {
        "true" => Ok(Some(true)),
        "false" => Ok(Some(false)),
        _ => Err(de::Error::custom("expected true or false")),
    }
}

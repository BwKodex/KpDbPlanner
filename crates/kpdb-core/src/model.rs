//! The in-memory Project model, deserialised straight from the manifest.

use indexmap::IndexMap;
use serde::de::IgnoredAny;
use serde::Deserialize;

/// Unknown keys are kept (and warned about), never rejected.
pub type Extra = IndexMap<String, IgnoredAny>;

/// The Logical types (the closed set).
pub const LOGICAL_TYPES: &[&str] = &[
    "boolean", "integer", "decimal", "float", "string", "binary", "date", "time", "datetime",
    "uuid", "json", "enum",
];

#[derive(Debug, Deserialize)]
pub struct Manifest {
    pub format_version: u32,
    pub name: Option<String>,
    #[serde(default)]
    pub dialects: Vec<String>,
    #[serde(default)]
    pub groups: IndexMap<String, Group>,
    #[serde(default)]
    pub tables: IndexMap<String, Table>,
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Debug, Deserialize)]
pub struct Group {
    pub display_name: Option<String>,
    pub comment: Option<String>,
    pub color: Option<String>,
    #[serde(default)]
    pub groups: IndexMap<String, Group>,
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Debug, Deserialize)]
pub struct Table {
    pub group: Option<String>,
    pub db_name: Option<String>,
    pub display_name: Option<String>,
    pub comment: Option<String>,
    #[serde(default)]
    pub primary_key: Vec<String>,
    #[serde(default)]
    pub fields: IndexMap<String, Field>,
    #[serde(default)]
    pub foreign_keys: IndexMap<String, ForeignKey>,
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Debug, Deserialize)]
pub struct Field {
    #[serde(rename = "type")]
    pub ty: String,
    pub bits: Option<u32>,
    pub unsigned: Option<bool>,
    pub length: Option<u32>,
    pub precision: Option<u32>,
    pub scale: Option<u32>,
    pub timezone: Option<bool>,
    #[serde(default)]
    pub nullable: bool,
    #[serde(default)]
    pub identity: bool,
    pub db_name: Option<String>,
    pub display_name: Option<String>,
    pub comment: Option<String>,
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Debug, Deserialize)]
pub struct ForeignKey {
    pub fields: Vec<String>,
    pub references: String,
    #[serde(default)]
    pub references_fields: Vec<String>,
    #[serde(flatten)]
    pub extra: Extra,
}

//! The in-memory Project model, deserialised straight from the manifest.

use indexmap::IndexMap;
use serde::Deserialize;

/// Unknown keys are kept (and warned about), never rejected.
pub type Extra = IndexMap<String, Raw>;

/// An unknown key's value, kept as written (TOML datetimes are not modelled).
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(untagged)]
pub enum Raw {
    Bool(bool),
    Int(i64),
    Float(f64),
    Str(String),
    Array(Vec<Raw>),
    Table(IndexMap<String, Raw>),
}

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
    pub unique: IndexMap<String, Unique>,
    #[serde(default)]
    pub indexes: IndexMap<String, Index>,
    #[serde(default)]
    pub checks: IndexMap<String, Check>,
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
    /// Native types, keyed by Dialect name; win over the Logical type.
    #[serde(default)]
    pub native: IndexMap<String, String>,
    pub default: Option<Default>,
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
    pub on_delete: Option<String>,
    pub on_update: Option<String>,
    pub db_name: Option<String>,
    #[serde(flatten)]
    pub extra: Extra,
}

/// A Field default: exactly one of `value`, `expression`, `sequence`
/// (checked by validation, so a bad default is a located Diagnostic).
#[derive(Debug, Deserialize)]
pub struct Default {
    pub value: Option<Literal>,
    pub expression: Option<String>,
    pub sequence: Option<String>,
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(untagged)]
pub enum Literal {
    Bool(bool),
    Int(i64),
    Float(f64),
    Str(String),
}

#[derive(Debug, Deserialize)]
pub struct Unique {
    #[serde(default)]
    pub fields: Vec<String>,
    pub db_name: Option<String>,
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Debug, Deserialize)]
pub struct Index {
    #[serde(default)]
    pub fields: Vec<String>,
    #[serde(default)]
    pub unique: bool,
    pub db_name: Option<String>,
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Debug, Deserialize)]
pub struct Check {
    pub expression: String,
    pub db_name: Option<String>,
    #[serde(flatten)]
    pub extra: Extra,
}

/// The five Dialects.
pub const DIALECTS: &[&str] = &["mssql", "postgresql", "mysql", "mariadb", "sqlite"];

/// Referential actions for `on_delete` / `on_update`.
pub const REFERENTIAL_ACTIONS: &[&str] = &[
    "no_action",
    "restrict",
    "cascade",
    "set_null",
    "set_default",
];

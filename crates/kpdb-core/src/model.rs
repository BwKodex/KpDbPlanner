//! The in-memory Project model, deserialised straight from the manifest.

use indexmap::IndexMap;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Unknown keys are kept (and warned about), never rejected.
pub type Extra = IndexMap<String, Raw>;

/// An unknown key's value, kept as written (TOML datetimes are not modelled).
#[derive(Debug, Clone, PartialEq, Deserialize, JsonSchema)]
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

#[derive(Debug, Deserialize, JsonSchema)]
pub struct Manifest {
    pub format_version: u32,
    /// The tool that last wrote the manifest, e.g. `kpdb 0.1.0`.
    pub generator: Option<String>,
    pub name: Option<String>,
    #[serde(default)]
    pub dialects: Vec<String>,
    /// The name of the default Layout: the file `layouts/<name>.toml`.
    pub default_layout: Option<String>,
    #[serde(default)]
    pub groups: IndexMap<String, Group>,
    #[serde(default)]
    pub tables: IndexMap<String, Table>,
    #[serde(default)]
    pub views: IndexMap<String, View>,
    #[serde(default)]
    pub procedures: IndexMap<String, Procedure>,
    #[serde(default)]
    pub triggers: IndexMap<String, Trigger>,
    #[serde(default)]
    pub sequences: IndexMap<String, Sequence>,
    #[serde(default)]
    pub enums: IndexMap<String, Enum>,
    /// Per-Target export settings (`[targets.ef]`, ...).
    #[serde(default)]
    pub targets: Targets,
    /// Named Sources the Project imports from (`[sources.<name>]`).
    #[serde(default)]
    pub sources: IndexMap<String, SourceConfig>,
    #[serde(flatten)]
    pub extra: Extra,
}

/// `[sources.<name>]`: a named place the Project imports from. Holds no
/// secrets; a live database is named by `connection`, stored in app settings.
#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct SourceConfig {
    /// What the Source is: `ddl` (a SQL file or folder of them).
    pub kind: String,
    /// The Dialect of the SQL.
    pub dialect: String,
    /// For `ddl`: a file or folder, relative to the Project folder.
    pub path: Option<String>,
    /// For a live database: the connection's name in app settings.
    pub connection: Option<String>,
    /// Only import objects matching one of these patterns (default: all).
    /// A pattern is matched against `schema.name`, or, when it has no `.`,
    /// against the name in any schema; `*` matches any run of characters
    /// and `?` one character; case-insensitive.
    #[serde(default)]
    pub include: Vec<String>,
    /// Skip objects matching one of these patterns (same syntax); wins over
    /// `include`.
    #[serde(default)]
    pub exclude: Vec<String>,
    #[serde(flatten)]
    pub extra: Extra,
}

/// `[<kind>.<id>.source]`: where an imported Object came from.
#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct ObjectSource {
    /// The name of the Source (a key of `[sources]`).
    pub source: Option<String>,
    pub dialect: Option<String>,
    /// The database schema the Object lived in.
    pub schema: Option<String>,
    pub db_name: Option<String>,
    #[serde(flatten)]
    pub extra: Extra,
}

/// The `[targets]` section: one optional sub-section per Target.
#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct Targets {
    pub ef: Option<crate::export::ef::EfSettings>,
    pub django: Option<DjangoTarget>,
    #[serde(flatten)]
    pub extra: Extra,
}

/// `[targets.django]`: how a Project is exported to Django.
#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct DjangoTarget {
    /// The Django version targeted, `major.minor` (default `5.2`); limits
    /// which model features the export uses.
    pub framework_version: Option<String>,
    /// App label for Objects whose Group has no mapping (default `core`).
    pub default_app: Option<String>,
    /// Group Id to app label; a nested Group inherits its parent's app.
    #[serde(default)]
    pub apps: IndexMap<String, String>,
    #[serde(flatten)]
    pub extra: Extra,
}

/// The kinds of Object, in the order `list` shows them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ObjectKind {
    Table,
    View,
    Procedure,
    Trigger,
    Sequence,
    Enum,
}

impl ObjectKind {
    pub const ALL: [ObjectKind; 6] = [
        ObjectKind::Table,
        ObjectKind::View,
        ObjectKind::Procedure,
        ObjectKind::Trigger,
        ObjectKind::Sequence,
        ObjectKind::Enum,
    ];

    /// The singular name used in output and `--kind`.
    pub fn as_str(self) -> &'static str {
        match self {
            ObjectKind::Table => "table",
            ObjectKind::View => "view",
            ObjectKind::Procedure => "procedure",
            ObjectKind::Trigger => "trigger",
            ObjectKind::Sequence => "sequence",
            ObjectKind::Enum => "enum",
        }
    }

    /// The manifest section holding Objects of this kind.
    pub fn section(self) -> &'static str {
        match self {
            ObjectKind::Table => "tables",
            ObjectKind::View => "views",
            ObjectKind::Procedure => "procedures",
            ObjectKind::Trigger => "triggers",
            ObjectKind::Sequence => "sequences",
            ObjectKind::Enum => "enums",
        }
    }

    pub fn parse(s: &str) -> Option<ObjectKind> {
        ObjectKind::ALL.into_iter().find(|k| k.as_str() == s)
    }
}

impl Manifest {
    /// Every Object Id of `kind`, in file order.
    pub fn ids(&self, kind: ObjectKind) -> Vec<&str> {
        fn keys<V>(m: &IndexMap<String, V>) -> Vec<&str> {
            m.keys().map(String::as_str).collect()
        }
        match kind {
            ObjectKind::Table => keys(&self.tables),
            ObjectKind::View => keys(&self.views),
            ObjectKind::Procedure => keys(&self.procedures),
            ObjectKind::Trigger => keys(&self.triggers),
            ObjectKind::Sequence => keys(&self.sequences),
            ObjectKind::Enum => keys(&self.enums),
        }
    }

    /// Every Object Id with its kind: kind order, then file order. An Id
    /// used by two kinds appears twice (validation reports that).
    pub fn objects(&self) -> Vec<(&str, ObjectKind)> {
        ObjectKind::ALL
            .into_iter()
            .flat_map(|k| self.ids(k).into_iter().map(move |id| (id, k)))
            .collect()
    }
}

/// A view; `depends_on` lists the Ids of the Objects it reads from.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct View {
    pub group: Option<String>,
    pub db_name: Option<String>,
    pub display_name: Option<String>,
    pub comment: Option<String>,
    /// Where an import got this Object from.
    pub source: Option<ObjectSource>,
    #[serde(default)]
    pub depends_on: Vec<String>,
    pub definition: Option<String>,
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct Procedure {
    pub group: Option<String>,
    pub db_name: Option<String>,
    pub display_name: Option<String>,
    pub comment: Option<String>,
    /// Where an import got this Object from.
    pub source: Option<ObjectSource>,
    pub definition: Option<String>,
    #[serde(flatten)]
    pub extra: Extra,
}

/// A trigger on one Table.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct Trigger {
    pub group: Option<String>,
    pub db_name: Option<String>,
    pub display_name: Option<String>,
    pub comment: Option<String>,
    /// Where an import got this Object from.
    pub source: Option<ObjectSource>,
    pub table: String,
    pub timing: Option<String>,
    #[serde(default)]
    pub events: Vec<String>,
    pub definition: Option<String>,
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct Sequence {
    pub group: Option<String>,
    pub db_name: Option<String>,
    pub display_name: Option<String>,
    pub comment: Option<String>,
    /// Where an import got this Object from.
    pub source: Option<ObjectSource>,
    pub start: Option<i64>,
    pub increment: Option<i64>,
    pub min_value: Option<i64>,
    pub max_value: Option<i64>,
    pub cycle: Option<bool>,
    #[serde(flatten)]
    pub extra: Extra,
}

/// An enum: keyed values, in file order.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct Enum {
    pub group: Option<String>,
    pub db_name: Option<String>,
    pub display_name: Option<String>,
    pub comment: Option<String>,
    /// Where an import got this Object from.
    pub source: Option<ObjectSource>,
    #[serde(default)]
    pub values: IndexMap<String, EnumValue>,
    #[serde(flatten)]
    pub extra: Extra,
}

/// One enum value. `value` is what the database stores (default: the key).
#[derive(Debug, Deserialize, JsonSchema)]
pub struct EnumValue {
    pub value: Option<String>,
    pub display_name: Option<String>,
    pub comment: Option<String>,
    #[serde(flatten)]
    pub extra: Extra,
}

pub const TRIGGER_TIMINGS: &[&str] = &["before", "after", "instead_of"];
pub const TRIGGER_EVENTS: &[&str] = &["insert", "update", "delete"];

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct Group {
    pub display_name: Option<String>,
    pub comment: Option<String>,
    pub color: Option<String>,
    #[serde(default)]
    pub groups: IndexMap<String, Group>,
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct Table {
    pub group: Option<String>,
    pub db_name: Option<String>,
    pub display_name: Option<String>,
    pub comment: Option<String>,
    /// Where an import got this Object from.
    pub source: Option<ObjectSource>,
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

#[derive(Debug, Deserialize, JsonSchema)]
pub struct Field {
    #[serde(rename = "type")]
    pub ty: String,
    pub bits: Option<u32>,
    pub unsigned: Option<bool>,
    pub length: Option<u32>,
    pub precision: Option<u32>,
    pub scale: Option<u32>,
    pub timezone: Option<bool>,
    /// For `enum` Fields: the Id of the enum Object that defines the values.
    #[serde(rename = "enum")]
    pub enum_ref: Option<String>,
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

#[derive(Debug, Deserialize, JsonSchema)]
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
#[derive(Debug, Deserialize, JsonSchema)]
pub struct Default {
    pub value: Option<Literal>,
    pub expression: Option<String>,
    pub sequence: Option<String>,
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum Literal {
    Bool(bool),
    Int(i64),
    Float(f64),
    Str(String),
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct Unique {
    #[serde(default)]
    pub fields: Vec<String>,
    pub db_name: Option<String>,
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct Index {
    #[serde(default)]
    pub fields: Vec<String>,
    #[serde(default)]
    pub unique: bool,
    pub db_name: Option<String>,
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Debug, Deserialize, JsonSchema)]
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

//! The seam between a dialect reader and the Plan engine: what a Source
//! contains, in the Source's own terms (db names, not Ids). Every reader
//! (PostgreSQL DDL now; other dialects, live introspection and code later)
//! produces a [`SourceModel`]; the planner turns it into a Plan. It is also
//! what a Baseline stores.

use indexmap::IndexMap;
use serde::{Deserialize, Serialize};

/// A possibly schema-qualified name as it is in the database.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct QualName {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schema: Option<String>,
    pub name: String,
}

impl QualName {
    pub fn new(schema: Option<&str>, name: &str) -> Self {
        QualName {
            schema: schema.map(String::from),
            name: name.to_string(),
        }
    }

    /// `schema.name`, or just `name`.
    pub fn display(&self) -> String {
        match &self.schema {
            Some(s) => format!("{s}.{}", self.name),
            None => self.name.clone(),
        }
    }
}

/// Everything a Source holds that the Project can express.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SourceModel {
    pub objects: Vec<SourceObject>,
}

impl SourceModel {
    pub fn find(&self, name: &QualName) -> Option<&SourceObject> {
        self.objects.iter().find(|o| &o.name == name)
    }
}

/// One Object of a Source.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SourceObject {
    pub name: QualName,
    /// The database comment, verbatim.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub comment: Option<String>,
    #[serde(flatten)]
    pub body: ObjectBody,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ObjectBody {
    Table(SourceTable),
    View(SourceView),
    Enum {
        values: Vec<String>,
    },
    Sequence {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        start: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        increment: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        min_value: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        max_value: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cycle: Option<bool>,
    },
}

impl ObjectBody {
    pub fn kind_name(&self) -> &'static str {
        match self {
            ObjectBody::Table(_) => "table",
            ObjectBody::View(_) => "view",
            ObjectBody::Enum { .. } => "enum",
            ObjectBody::Sequence { .. } => "sequence",
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SourceView {
    /// The `SELECT` text of the view.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub definition: Option<String>,
    /// Relations the view reads from, found by parsing its body.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub depends_on: Vec<QualName>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SourceTable {
    /// Columns by db name, in declaration order.
    pub columns: IndexMap<String, SourceColumn>,
    /// Db names of the primary key columns.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub primary_key: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unique: Vec<SourceUnique>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub indexes: Vec<SourceIndex>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub checks: Vec<SourceCheck>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub foreign_keys: Vec<SourceForeignKey>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SourceColumn {
    /// A Logical type name.
    #[serde(rename = "type")]
    pub ty: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bits: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub length: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub precision: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scale: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timezone: Option<bool>,
    /// The type verbatim, kept when the Logical type does not say it all.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub native: Option<String>,
    /// A user-defined type (an enum) the column uses.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user_type: Option<QualName>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub nullable: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub identity: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<SourceDefault>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub comment: Option<String>,
}

impl SourceColumn {
    pub fn new(ty: &str) -> Self {
        SourceColumn {
            ty: ty.to_string(),
            bits: None,
            length: None,
            precision: None,
            scale: None,
            timezone: None,
            native: None,
            user_type: None,
            nullable: true,
            identity: false,
            default: None,
            comment: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SourceDefault {
    Bool {
        value: bool,
    },
    Int {
        value: i64,
    },
    Float {
        value: f64,
    },
    Str {
        value: String,
    },
    /// SQL text, kept verbatim.
    Expression {
        text: String,
    },
    /// `nextval('seq')` of a sequence.
    Sequence {
        name: QualName,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SourceUnique {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub columns: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SourceIndex {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub columns: Vec<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unique: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SourceCheck {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub expression: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SourceForeignKey {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub columns: Vec<String>,
    pub references: QualName,
    /// Empty: the referenced table's primary key.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub references_columns: Vec<String>,
    /// A referential action name from the Project's set (`cascade`, ...).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on_delete: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on_update: Option<String>,
}

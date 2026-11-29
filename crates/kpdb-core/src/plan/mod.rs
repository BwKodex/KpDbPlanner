//! The Plan engine: a reviewable list of typed changes against the current
//! Project, shown before anything is written and applied on confirmation as
//! one undoable Session step ([`Plan::apply`]). Import builds Plans
//! ([`import`]); sync will too. A Plan also carries the Baseline that
//! applying it writes, and the report (Diagnostics) of what could not be
//! planned.
//!
//! The change list is `#[non_exhaustive]`: re-import and sync add changes
//! that update and remove, next to the additions import needs.

mod apply;
pub mod import;

use serde::Serialize;

use crate::baseline::Baseline;
use crate::command::{Applied, Rejected, Session};
use crate::diagnostic::Diagnostic;
use crate::model::Literal;

/// Where an imported Object came from (recorded in the Object's `source`).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SourceRef {
    pub source: String,
    pub dialect: String,
    pub schema: Option<String>,
    pub db_name: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum NewDefault {
    Value { value: Literal },
    Expression { expression: String },
    Sequence { sequence: String },
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct NewField {
    pub id: String,
    pub db_name: String,
    #[serde(rename = "type")]
    pub ty: String,
    pub bits: Option<u32>,
    pub length: Option<u32>,
    pub precision: Option<u32>,
    pub scale: Option<u32>,
    pub timezone: Option<bool>,
    /// Native type for the Source's Dialect.
    pub native: Option<String>,
    pub enum_ref: Option<String>,
    pub nullable: bool,
    pub identity: bool,
    pub default: Option<NewDefault>,
    pub comment: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct NewKey {
    pub id: String,
    pub db_name: Option<String>,
    pub fields: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct NewIndex {
    pub id: String,
    pub db_name: Option<String>,
    pub fields: Vec<String>,
    pub unique: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct NewCheck {
    pub id: String,
    pub db_name: Option<String>,
    pub expression: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct NewForeignKey {
    pub id: String,
    pub db_name: Option<String>,
    pub fields: Vec<String>,
    pub references: String,
    pub references_fields: Vec<String>,
    pub on_delete: Option<String>,
    pub on_update: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct NewTable {
    pub fields: Vec<NewField>,
    pub primary_key: Vec<String>,
    pub unique: Vec<NewKey>,
    pub indexes: Vec<NewIndex>,
    pub checks: Vec<NewCheck>,
    pub foreign_keys: Vec<NewForeignKey>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum NewBody {
    Table(NewTable),
    View {
        definition: Option<String>,
        depends_on: Vec<String>,
    },
    Enum {
        values: Vec<String>,
    },
    Sequence {
        start: Option<i64>,
        increment: Option<i64>,
        min_value: Option<i64>,
        max_value: Option<i64>,
        cycle: Option<bool>,
    },
}

/// A new Object, complete with Id, Group and where it came from.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct NewObject {
    pub id: String,
    /// `table`, `view`, `enum` or `sequence`.
    pub kind: String,
    /// Group Id; `None` is the Project root.
    pub group: Option<String>,
    pub db_name: String,
    pub comment: Option<String>,
    pub source: Option<SourceRef>,
    pub body: NewBody,
}

/// One change a Plan makes.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "change", rename_all = "snake_case")]
#[non_exhaustive]
pub enum Change {
    AddGroup {
        id: String,
        parent: Option<String>,
        display_name: Option<String>,
    },
    AddObject(Box<NewObject>),
}

impl Change {
    /// The Id the change is about.
    pub fn id(&self) -> &str {
        match self {
            Change::AddGroup { id, .. } => id,
            Change::AddObject(o) => &o.id,
        }
    }

    /// One line for the review: what is added, where, and how big.
    pub fn describe(&self) -> String {
        match self {
            Change::AddGroup {
                id, display_name, ..
            } => match display_name {
                Some(n) if n != id => format!("add group `{id}` (\"{n}\")"),
                _ => format!("add group `{id}`"),
            },
            Change::AddObject(o) => {
                let place = o
                    .group
                    .as_deref()
                    .map_or("at the root".to_string(), |g| format!("in group `{g}`"));
                let detail = match &o.body {
                    NewBody::Table(t) => {
                        let mut parts = vec![format!("{} fields", t.fields.len())];
                        if !t.primary_key.is_empty() {
                            parts.push(format!("primary key ({})", t.primary_key.join(", ")));
                        }
                        let others = t.unique.len() + t.indexes.len() + t.checks.len();
                        if others > 0 {
                            parts.push(format!("{others} other constraints"));
                        }
                        if !t.foreign_keys.is_empty() {
                            parts.push(format!("{} foreign keys", t.foreign_keys.len()));
                        }
                        format!(": {}", parts.join(", "))
                    }
                    NewBody::Enum { values } => format!(": {} values", values.len()),
                    NewBody::View { depends_on, .. } if !depends_on.is_empty() => {
                        format!(": reads {}", depends_on.join(", "))
                    }
                    _ => String::new(),
                };
                let src = o
                    .source
                    .as_ref()
                    .map(|s| match &s.schema {
                        Some(sc) => format!(" [{sc}.{}]", s.db_name),
                        None => format!(" [{}]", s.db_name),
                    })
                    .unwrap_or_default();
                format!("add {} `{}` {place}{src}{detail}", o.kind, o.id)
            }
        }
    }
}

/// The reviewable list of changes of one import (or sync).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Plan {
    /// The Source's name.
    pub source: String,
    pub dialect: String,
    pub changes: Vec<Change>,
    /// The report: failed statements, what the model cannot express,
    /// what was left out and why.
    pub diagnostics: Vec<Diagnostic>,
    /// The Baseline applying the Plan writes.
    pub baseline: Baseline,
}

impl Plan {
    pub fn is_empty(&self) -> bool {
        self.changes.is_empty()
    }

    /// Whether the report holds errors (failed statements, bad Source).
    pub fn has_errors(&self) -> bool {
        self.diagnostics.iter().any(Diagnostic::is_error)
    }

    /// The Plan as text for review.
    pub fn render(&self) -> String {
        let mut out = format!(
            "Plan for source `{}` ({}): {} changes\n",
            self.source,
            self.dialect,
            self.changes.len()
        );
        for c in &self.changes {
            out.push_str(&format!("  {}\n", c.describe()));
        }
        out
    }

    /// Apply every change, and write the Baseline, as one undoable step.
    /// On rejection nothing changed. Saving to disk stays a separate step
    /// ([`Session::save`]).
    pub fn apply(&self, session: &mut Session) -> Result<Applied, Rejected> {
        session.apply(&apply::ApplyPlan(self))
    }
}

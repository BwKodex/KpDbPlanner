//! Read-only views of a Project for `list` and `show` (and, later, the app's
//! summary-plus-details protocol). Serialisable; the CLI wraps them in a
//! versioned envelope.

use serde::Serialize;

use crate::model::{Field, Group, Table};
use crate::project::Project;

#[derive(Debug, Serialize)]
pub struct GroupSummary {
    pub id: String,
    pub parent: Option<String>,
    pub display_name: String,
}

#[derive(Debug, Serialize)]
pub struct ObjectSummary {
    pub id: String,
    pub kind: &'static str,
    pub group: Option<String>,
    pub db_name: String,
    pub display_name: String,
}

#[derive(Debug, Serialize)]
pub struct Listing {
    pub groups: Vec<GroupSummary>,
    pub objects: Vec<ObjectSummary>,
}

#[derive(Debug, Serialize)]
pub struct FieldView {
    pub id: String,
    #[serde(rename = "type")]
    pub ty: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bits: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unsigned: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub length: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub precision: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scale: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub timezone: Option<bool>,
    pub nullable: bool,
    pub identity: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub db_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub comment: Option<String>,
}

impl FieldView {
    fn new(id: &str, f: &Field) -> Self {
        FieldView {
            id: id.into(),
            ty: f.ty.clone(),
            bits: f.bits,
            unsigned: f.unsigned,
            length: f.length,
            precision: f.precision,
            scale: f.scale,
            timezone: f.timezone,
            nullable: f.nullable,
            identity: f.identity,
            db_name: f.db_name.clone(),
            display_name: f.display_name.clone(),
            comment: f.comment.clone(),
        }
    }

    /// e.g. `decimal(precision=12, scale=2)`.
    pub fn type_label(&self) -> String {
        let mut opts = Vec::new();
        if let Some(v) = self.bits {
            opts.push(format!("bits={v}"));
        }
        if let Some(v) = self.unsigned {
            opts.push(format!("unsigned={v}"));
        }
        if let Some(v) = self.length {
            opts.push(format!("length={v}"));
        }
        if let Some(v) = self.precision {
            opts.push(format!("precision={v}"));
        }
        if let Some(v) = self.scale {
            opts.push(format!("scale={v}"));
        }
        if let Some(v) = self.timezone {
            opts.push(format!("timezone={v}"));
        }
        if opts.is_empty() {
            self.ty.clone()
        } else {
            format!("{}({})", self.ty, opts.join(", "))
        }
    }
}

#[derive(Debug, Serialize)]
pub struct ForeignKeyView {
    pub id: String,
    pub fields: Vec<String>,
    pub references: String,
    pub references_fields: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct TableDetail {
    pub kind: &'static str,
    pub id: String,
    pub group: Option<String>,
    pub db_name: String,
    pub display_name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub comment: Option<String>,
    pub primary_key: Vec<String>,
    pub fields: Vec<FieldView>,
    pub foreign_keys: Vec<ForeignKeyView>,
}

#[derive(Debug, Serialize)]
pub struct GroupDetail {
    pub kind: &'static str,
    pub id: String,
    pub parent: Option<String>,
    pub display_name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub comment: Option<String>,
    pub groups: Vec<String>,
    pub objects: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct FieldDetail {
    pub kind: &'static str,
    /// Id path, `table.field`.
    pub id: String,
    pub table: String,
    #[serde(flatten)]
    pub field: FieldView,
}

#[derive(Debug, Serialize)]
#[serde(untagged)]
pub enum Shown {
    Table(TableDetail),
    Group(GroupDetail),
    Field(FieldDetail),
}

fn table_names(id: &str, t: &Table) -> (String, String) {
    let db = t.db_name.clone().unwrap_or_else(|| id.to_string());
    let display = t.display_name.clone().unwrap_or_else(|| db.clone());
    (db, display)
}

fn group_display(id: &str, g: &Group) -> String {
    g.display_name.clone().unwrap_or_else(|| id.to_string())
}

/// Depth-first, file order: (id, group, parent).
fn walk<'a>(
    groups: &'a indexmap::IndexMap<String, Group>,
    parent: Option<&'a str>,
    out: &mut Vec<(&'a str, &'a Group, Option<&'a str>)>,
) {
    for (id, g) in groups {
        out.push((id, g, parent));
        walk(&g.groups, Some(id), out);
    }
}

impl Project {
    fn flat_groups(&self) -> Vec<(&str, &Group, Option<&str>)> {
        let mut out = Vec::new();
        walk(&self.manifest.groups, None, &mut out);
        out
    }

    pub fn list(&self) -> Listing {
        let groups = self
            .flat_groups()
            .into_iter()
            .map(|(id, g, parent)| GroupSummary {
                id: id.into(),
                parent: parent.map(Into::into),
                display_name: group_display(id, g),
            })
            .collect();
        let objects = self
            .manifest
            .tables
            .iter()
            .map(|(id, t)| {
                let (db_name, display_name) = table_names(id, t);
                ObjectSummary {
                    id: id.clone(),
                    kind: "table",
                    group: t.group.clone(),
                    db_name,
                    display_name,
                }
            })
            .collect();
        Listing { groups, objects }
    }

    /// Look up an Object, Group, or `table.field` Id path. Objects win over
    /// Groups when an Id is used for both.
    pub fn show(&self, id: &str) -> Option<Shown> {
        if let Some(t) = self.manifest.tables.get(id) {
            return Some(Shown::Table(self.table_detail(id, t)));
        }
        if let Some((gid, g, parent)) = self.flat_groups().into_iter().find(|(gid, ..)| *gid == id)
        {
            return Some(Shown::Group(GroupDetail {
                kind: "group",
                id: gid.into(),
                parent: parent.map(Into::into),
                display_name: group_display(gid, g),
                comment: g.comment.clone(),
                groups: g.groups.keys().cloned().collect(),
                objects: self
                    .manifest
                    .tables
                    .iter()
                    .filter(|(_, t)| t.group.as_deref() == Some(gid))
                    .map(|(tid, _)| tid.clone())
                    .collect(),
            }));
        }
        let (tid, fid) = id.split_once('.')?;
        let f = self.manifest.tables.get(tid)?.fields.get(fid)?;
        Some(Shown::Field(FieldDetail {
            kind: "field",
            id: id.into(),
            table: tid.into(),
            field: FieldView::new(fid, f),
        }))
    }

    fn table_detail(&self, id: &str, t: &Table) -> TableDetail {
        let (db_name, display_name) = table_names(id, t);
        TableDetail {
            kind: "table",
            id: id.into(),
            group: t.group.clone(),
            db_name,
            display_name,
            comment: t.comment.clone(),
            primary_key: t.primary_key.clone(),
            fields: t
                .fields
                .iter()
                .map(|(fid, f)| FieldView::new(fid, f))
                .collect(),
            foreign_keys: t
                .foreign_keys
                .iter()
                .map(|(kid, fk)| ForeignKeyView {
                    id: kid.clone(),
                    fields: fk.fields.clone(),
                    references: fk.references.clone(),
                    references_fields: fk.references_fields.clone(),
                })
                .collect(),
        }
    }
}

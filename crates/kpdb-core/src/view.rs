//! Read-only views of a Project for `list` and `show` (and, later, the app's
//! summary-plus-details protocol). Serialisable; the CLI wraps them in a
//! versioned envelope.

use indexmap::IndexMap;
use serde::Serialize;

use crate::model::{Default as FieldDefault, Field, Group, Literal, ObjectKind, Table};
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
    /// Ids from the top-level Group down to `group`; empty at the root.
    pub group_path: Vec<String>,
    pub db_name: String,
    pub display_name: String,
}

#[derive(Debug, Serialize)]
pub struct Listing {
    pub groups: Vec<GroupSummary>,
    pub objects: Vec<ObjectSummary>,
}

/// A Field default, as written: exactly one member is set.
#[derive(Debug, Serialize)]
pub struct DefaultView {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value: Option<Literal>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expression: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sequence: Option<String>,
}

impl DefaultView {
    fn new(d: &FieldDefault) -> Self {
        DefaultView {
            value: d.value.clone(),
            expression: d.expression.clone(),
            sequence: d.sequence.clone(),
        }
    }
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
    /// The enum Object a `enum` Field takes its values from.
    #[serde(rename = "enum", skip_serializing_if = "Option::is_none")]
    pub enum_ref: Option<String>,
    pub nullable: bool,
    pub identity: bool,
    /// Native types by Dialect.
    #[serde(skip_serializing_if = "IndexMap::is_empty")]
    pub native: IndexMap<String, String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default: Option<DefaultView>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub db_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub comment: Option<String>,
}

impl FieldView {
    pub fn new(id: &str, f: &Field) -> Self {
        FieldView {
            id: id.into(),
            ty: f.ty.clone(),
            bits: f.bits,
            unsigned: f.unsigned,
            length: f.length,
            precision: f.precision,
            scale: f.scale,
            timezone: f.timezone,
            enum_ref: f.enum_ref.clone(),
            nullable: f.nullable,
            identity: f.identity,
            native: f.native.clone(),
            default: f.default.as_ref().map(DefaultView::new),
            db_name: f.db_name.clone(),
            display_name: f.display_name.clone(),
            comment: f.comment.clone(),
        }
    }

    /// e.g. `decimal(precision=12, scale=2)`, or `enum<status>`.
    pub fn type_label(&self) -> String {
        if let (true, Some(e)) = (self.ty == "enum", &self.enum_ref) {
            return format!("enum<{e}>");
        }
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
    #[serde(skip_serializing_if = "Option::is_none")]
    pub on_delete: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub on_update: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub db_name: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct UniqueView {
    pub id: String,
    pub fields: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub db_name: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct IndexView {
    pub id: String,
    pub fields: Vec<String>,
    pub unique: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub db_name: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct CheckView {
    pub id: String,
    pub expression: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub db_name: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct TableDetail {
    pub kind: &'static str,
    pub id: String,
    pub group: Option<String>,
    pub group_path: Vec<String>,
    pub db_name: String,
    pub display_name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub comment: Option<String>,
    pub primary_key: Vec<String>,
    pub fields: Vec<FieldView>,
    pub unique: Vec<UniqueView>,
    pub indexes: Vec<IndexView>,
    pub checks: Vec<CheckView>,
    pub foreign_keys: Vec<ForeignKeyView>,
}

/// What every Object kind shows.
#[derive(Debug, Serialize)]
pub struct Head {
    pub kind: &'static str,
    pub id: String,
    pub group: Option<String>,
    pub group_path: Vec<String>,
    pub db_name: String,
    pub display_name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub comment: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct ViewDetail {
    #[serde(flatten)]
    pub head: Head,
    pub depends_on: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub definition: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct ProcedureDetail {
    #[serde(flatten)]
    pub head: Head,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub definition: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct TriggerDetail {
    #[serde(flatten)]
    pub head: Head,
    pub table: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub timing: Option<String>,
    pub events: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub definition: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct SequenceDetail {
    #[serde(flatten)]
    pub head: Head,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub start: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub increment: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min_value: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_value: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cycle: Option<bool>,
}

#[derive(Debug, Serialize)]
pub struct EnumValueView {
    pub id: String,
    /// What the database stores (the Id when not set explicitly).
    pub value: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub comment: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct EnumDetail {
    #[serde(flatten)]
    pub head: Head,
    /// In file order.
    pub values: Vec<EnumValueView>,
}

#[derive(Debug, Serialize)]
pub struct GroupDetail {
    pub kind: &'static str,
    pub id: String,
    pub parent: Option<String>,
    /// Ids from the top-level Group down to this one.
    pub path: Vec<String>,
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
    View(ViewDetail),
    Procedure(ProcedureDetail),
    Trigger(TriggerDetail),
    Sequence(SequenceDetail),
    Enum(EnumDetail),
    Group(GroupDetail),
    Field(FieldDetail),
}

/// The attributes every Object kind shares, borrowed from its model type.
struct Common<'a> {
    id: &'a str,
    kind: ObjectKind,
    group: Option<&'a str>,
    group_path: Vec<String>,
    db_name: Option<&'a str>,
    display_name: Option<&'a str>,
    comment: Option<&'a str>,
}

impl Common<'_> {
    /// The db name defaults to the Id, the display name to the db name.
    fn names(&self) -> (String, String) {
        let db = self.db_name.unwrap_or(self.id).to_string();
        let display = self.display_name.map_or_else(|| db.clone(), String::from);
        (db, display)
    }

    fn head(&self) -> Head {
        let (db_name, display_name) = self.names();
        Head {
            kind: self.kind.as_str(),
            id: self.id.into(),
            group: self.group.map(Into::into),
            group_path: self.group_path.clone(),
            db_name,
            display_name,
            comment: self.comment.map(Into::into),
        }
    }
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

    /// Ids from the top-level Group down to `group`; empty at the root.
    fn group_path(&self, group: Option<&str>) -> Vec<String> {
        Self::group_path_in(&self.flat_groups(), group)
    }

    /// [`Self::group_path`] over a Group list built once: `commons` asks for
    /// every Object's path, and walking the whole Group tree per Object made
    /// listing 5,000 Tables cost 5 ms.
    fn group_path_in(flat: &[(&str, &Group, Option<&str>)], group: Option<&str>) -> Vec<String> {
        let mut path = Vec::new();
        let mut cur = group;
        while let Some(g) = cur {
            path.push(g.to_string());
            cur = flat.iter().find(|(id, ..)| *id == g).and_then(|x| x.2);
            if path.len() > flat.len() {
                break;
            }
        }
        path.reverse();
        path
    }

    /// Every Object's shared attributes: kind order, then file order.
    fn commons(&self) -> Vec<Common<'_>> {
        let m = &self.manifest;
        let flat = self.flat_groups();
        let mut out = Vec::new();
        for (id, t) in &m.tables {
            out.push(Common {
                id,
                kind: ObjectKind::Table,
                group: t.group.as_deref(),
                group_path: Self::group_path_in(&flat, t.group.as_deref()),
                db_name: t.db_name.as_deref(),
                display_name: t.display_name.as_deref(),
                comment: t.comment.as_deref(),
            });
        }
        for (id, v) in &m.views {
            out.push(Common {
                id,
                kind: ObjectKind::View,
                group: v.group.as_deref(),
                group_path: Self::group_path_in(&flat, v.group.as_deref()),
                db_name: v.db_name.as_deref(),
                display_name: v.display_name.as_deref(),
                comment: v.comment.as_deref(),
            });
        }
        for (id, p) in &m.procedures {
            out.push(Common {
                id,
                kind: ObjectKind::Procedure,
                group: p.group.as_deref(),
                group_path: Self::group_path_in(&flat, p.group.as_deref()),
                db_name: p.db_name.as_deref(),
                display_name: p.display_name.as_deref(),
                comment: p.comment.as_deref(),
            });
        }
        for (id, t) in &m.triggers {
            out.push(Common {
                id,
                kind: ObjectKind::Trigger,
                group: t.group.as_deref(),
                group_path: Self::group_path_in(&flat, t.group.as_deref()),
                db_name: t.db_name.as_deref(),
                display_name: t.display_name.as_deref(),
                comment: t.comment.as_deref(),
            });
        }
        for (id, s) in &m.sequences {
            out.push(Common {
                id,
                kind: ObjectKind::Sequence,
                group: s.group.as_deref(),
                group_path: Self::group_path_in(&flat, s.group.as_deref()),
                db_name: s.db_name.as_deref(),
                display_name: s.display_name.as_deref(),
                comment: s.comment.as_deref(),
            });
        }
        for (id, e) in &m.enums {
            out.push(Common {
                id,
                kind: ObjectKind::Enum,
                group: e.group.as_deref(),
                group_path: Self::group_path_in(&flat, e.group.as_deref()),
                db_name: e.db_name.as_deref(),
                display_name: e.display_name.as_deref(),
                comment: e.comment.as_deref(),
            });
        }
        out
    }

    /// The Groups and the Objects, optionally only Objects of one kind (the
    /// Groups are always listed: they are the structure the Objects sit in).
    pub fn list(&self, kind: Option<ObjectKind>) -> Listing {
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
            .commons()
            .into_iter()
            .filter(|c| kind.is_none_or(|k| k == c.kind))
            .map(|c| {
                let (db_name, display_name) = c.names();
                ObjectSummary {
                    id: c.id.into(),
                    kind: c.kind.as_str(),
                    group: c.group.map(Into::into),
                    group_path: c.group_path,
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
        if let Some(o) = self.show_object(id) {
            return Some(o);
        }
        if let Some((gid, g, parent)) = self.flat_groups().into_iter().find(|(gid, ..)| *gid == id)
        {
            return Some(Shown::Group(GroupDetail {
                kind: "group",
                id: gid.into(),
                parent: parent.map(Into::into),
                path: self.group_path(Some(gid)),
                display_name: group_display(gid, g),
                comment: g.comment.clone(),
                groups: g.groups.keys().cloned().collect(),
                objects: self
                    .commons()
                    .into_iter()
                    .filter(|c| c.group == Some(gid))
                    .map(|c| c.id.to_string())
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

    fn show_object(&self, id: &str) -> Option<Shown> {
        let c = self.commons().into_iter().find(|c| c.id == id)?;
        let m = &self.manifest;
        Some(match c.kind {
            ObjectKind::Table => Shown::Table(table_detail(&c, &m.tables[id])),
            ObjectKind::View => {
                let v = &m.views[id];
                Shown::View(ViewDetail {
                    head: c.head(),
                    depends_on: v.depends_on.clone(),
                    definition: v.definition.clone(),
                })
            }
            ObjectKind::Procedure => Shown::Procedure(ProcedureDetail {
                head: c.head(),
                definition: m.procedures[id].definition.clone(),
            }),
            ObjectKind::Trigger => {
                let t = &m.triggers[id];
                Shown::Trigger(TriggerDetail {
                    head: c.head(),
                    table: t.table.clone(),
                    timing: t.timing.clone(),
                    events: t.events.clone(),
                    definition: t.definition.clone(),
                })
            }
            ObjectKind::Sequence => {
                let s = &m.sequences[id];
                Shown::Sequence(SequenceDetail {
                    head: c.head(),
                    start: s.start,
                    increment: s.increment,
                    min_value: s.min_value,
                    max_value: s.max_value,
                    cycle: s.cycle,
                })
            }
            ObjectKind::Enum => Shown::Enum(EnumDetail {
                head: c.head(),
                values: m.enums[id]
                    .values
                    .iter()
                    .map(|(vid, v)| EnumValueView {
                        id: vid.clone(),
                        value: v.value.clone().unwrap_or_else(|| vid.clone()),
                        display_name: v.display_name.clone(),
                        comment: v.comment.clone(),
                    })
                    .collect(),
            }),
        })
    }
}

fn table_detail(c: &Common, t: &Table) -> TableDetail {
    let (db_name, display_name) = c.names();
    TableDetail {
        kind: "table",
        id: c.id.into(),
        group: t.group.clone(),
        group_path: c.group_path.clone(),
        db_name,
        display_name,
        comment: t.comment.clone(),
        primary_key: t.primary_key.clone(),
        fields: t
            .fields
            .iter()
            .map(|(fid, f)| FieldView::new(fid, f))
            .collect(),
        unique: t
            .unique
            .iter()
            .map(|(kid, u)| UniqueView {
                id: kid.clone(),
                fields: u.fields.clone(),
                db_name: u.db_name.clone(),
            })
            .collect(),
        indexes: t
            .indexes
            .iter()
            .map(|(kid, ix)| IndexView {
                id: kid.clone(),
                fields: ix.fields.clone(),
                unique: ix.unique,
                db_name: ix.db_name.clone(),
            })
            .collect(),
        checks: t
            .checks
            .iter()
            .map(|(kid, ck)| CheckView {
                id: kid.clone(),
                expression: ck.expression.clone(),
                db_name: ck.db_name.clone(),
            })
            .collect(),
        foreign_keys: t
            .foreign_keys
            .iter()
            .map(|(kid, fk)| ForeignKeyView {
                id: kid.clone(),
                fields: fk.fields.clone(),
                references: fk.references.clone(),
                references_fields: fk.references_fields.clone(),
                on_delete: fk.on_delete.clone(),
                on_update: fk.on_update.clone(),
                db_name: fk.db_name.clone(),
            })
            .collect(),
    }
}

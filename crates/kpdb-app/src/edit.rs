//! The editing half of the command layer: `edit` turns an [`EditRequest`]
//! into a core command and applies it, `inspector` reads everything the
//! forms need, `impact` lists what a delete would break, and the settings
//! and save-overwrite commands. All of it goes through the same Session as
//! every other edit, so undo, validation and save are shared (ADR 0005).

use kpdb_core::command::{
    AddCheck, AddField, AddForeignKey, AddGroup, AddIndex, AddObject, AddTable, AddUnique,
    ConstraintKind, DeleteConstraint, DeleteEnumValue, DeleteField, DeleteGroup, DeleteObject,
    EditField, EditForeignKey, EditGroup, EditObject, FieldEdit, GroupContents, GroupEdit,
    MoveObject, ObjectAttr, ReferenceKind, SetEnumValue, SetPrimaryKey,
};
use kpdb_core::command::{
    BulkDeleteObjects, BulkEditFields, BulkEditObjects, BulkMoveObjects, Command, Session,
};
use kpdb_core::model::{Literal, ObjectKind};
use kpdb_core::view::Shown;

use crate::core::{error, save_error, NOT_FOUND};
use crate::dto::{ChangeEvent, CommandError};
use crate::dto_edit::*;
use crate::AppCore;

/// An edit's attribute or value is not understood.
pub const BAD_EDIT: &str = "KP1530";
/// An app setting could not be written.
pub const SETTINGS_WRITE: &str = "KP1531";

fn bad(message: String) -> CommandError {
    error(BAD_EDIT, &message)
}

fn text(v: &Option<String>) -> Option<String> {
    v.clone().filter(|s| !s.is_empty())
}

fn parse<T: std::str::FromStr>(key: &str, v: &str) -> Result<T, CommandError> {
    v.trim()
        .parse()
        .map_err(|_| bad(format!("`{v}` is not a valid value for `{key}`")))
}

fn opt_num<T: std::str::FromStr>(key: &str, v: &Option<String>) -> Result<Option<T>, CommandError> {
    match v.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(s) => parse(key, s).map(Some),
        None => Ok(None),
    }
}

fn flag(key: &str, v: &Option<String>) -> Result<bool, CommandError> {
    match v.as_deref().map(str::trim) {
        None | Some("") | Some("false") => Ok(false),
        Some("true") => Ok(true),
        Some(other) => Err(bad(format!("`{other}` is not true or false (`{key}`)"))),
    }
}

fn list(v: &Option<String>) -> Vec<String> {
    v.as_deref()
        .unwrap_or("")
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from)
        .collect()
}

fn literal(s: &str) -> Literal {
    match s.trim() {
        "true" => Literal::Bool(true),
        "false" => Literal::Bool(false),
        t => t
            .parse::<i64>()
            .map(Literal::Int)
            .or_else(|_| t.parse::<f64>().map(Literal::Float))
            .unwrap_or_else(|_| Literal::Str(s.to_string())),
    }
}

fn field_edits(attrs: &[Attr]) -> Result<Vec<FieldEdit>, CommandError> {
    attrs
        .iter()
        .map(|a| {
            let v = &a.value;
            Ok(match a.key.as_str() {
                "type" => {
                    FieldEdit::Type(text(v).ok_or_else(|| bad("a Field needs a type".to_string()))?)
                }
                "nullable" => FieldEdit::Nullable(flag("nullable", v)?),
                "identity" => FieldEdit::Identity(flag("identity", v)?),
                "unsigned" => FieldEdit::Unsigned(flag("unsigned", v)?),
                "timezone" => FieldEdit::Timezone(flag("timezone", v)?),
                "length" => FieldEdit::Length(opt_num("length", v)?),
                "bits" => FieldEdit::Bits(opt_num("bits", v)?),
                "precision" => FieldEdit::Precision(opt_num("precision", v)?),
                "scale" => FieldEdit::Scale(opt_num("scale", v)?),
                "enum" => FieldEdit::EnumRef(text(v)),
                "default_value" => FieldEdit::DefaultValue(text(v).map(|s| literal(&s))),
                "default_expression" => FieldEdit::DefaultExpression(text(v)),
                "default_sequence" => FieldEdit::DefaultSequence(text(v)),
                "db_name" => FieldEdit::DbName(text(v)),
                "display_name" => FieldEdit::DisplayName(text(v)),
                "comment" => FieldEdit::Comment(text(v)),
                other => return Err(bad(format!("a Field has no attribute `{other}`"))),
            })
        })
        .collect()
}

fn object_attrs(attrs: &[Attr]) -> Result<Vec<ObjectAttr>, CommandError> {
    attrs
        .iter()
        .map(|a| {
            let v = &a.value;
            Ok(match a.key.as_str() {
                "db_name" => ObjectAttr::DbName(text(v)),
                "display_name" => ObjectAttr::DisplayName(text(v)),
                "comment" => ObjectAttr::Comment(text(v)),
                "definition" => ObjectAttr::Definition(text(v)),
                "depends_on" => ObjectAttr::DependsOn(list(v)),
                "table" => ObjectAttr::Table(
                    text(v).ok_or_else(|| bad("a trigger needs a Table".to_string()))?,
                ),
                "timing" => ObjectAttr::Timing(text(v)),
                "events" => ObjectAttr::Events(list(v)),
                "start" => ObjectAttr::Start(opt_num("start", v)?),
                "increment" => ObjectAttr::Increment(opt_num("increment", v)?),
                "min_value" => ObjectAttr::MinValue(opt_num("min_value", v)?),
                "max_value" => ObjectAttr::MaxValue(opt_num("max_value", v)?),
                "cycle" => ObjectAttr::Cycle(match v.as_deref().map(str::trim) {
                    None | Some("") => None,
                    Some(_) => Some(flag("cycle", v)?),
                }),
                other => return Err(bad(format!("an Object has no attribute `{other}`"))),
            })
        })
        .collect()
}

fn group_edits(attrs: &[Attr]) -> Result<Vec<GroupEdit>, CommandError> {
    attrs
        .iter()
        .map(|a| {
            Ok(match a.key.as_str() {
                "display_name" => GroupEdit::DisplayName(text(&a.value)),
                "comment" => GroupEdit::Comment(text(&a.value)),
                "color" => GroupEdit::Color(text(&a.value)),
                other => return Err(bad(format!("a Group has no attribute `{other}`"))),
            })
        })
        .collect()
}

fn kind_of(name: &str) -> Result<ObjectKind, CommandError> {
    ObjectKind::parse(name).ok_or_else(|| bad(format!("`{name}` is not an Object kind")))
}

fn constraint_kind(name: &str) -> Result<ConstraintKind, CommandError> {
    Ok(match name {
        "unique" => ConstraintKind::Unique,
        "index" => ConstraintKind::Index,
        "check" => ConstraintKind::Check,
        "foreign_key" => ConstraintKind::ForeignKey,
        other => return Err(bad(format!("`{other}` is not a constraint kind"))),
    })
}

/// Build the core command for a request.
fn command(req: EditRequest) -> Result<Box<dyn Command>, CommandError> {
    use EditRequest as R;
    Ok(match req {
        R::AddTable {
            group,
            id,
            db_name,
            display_name,
        } => Box::new(AddTable {
            id: text(&id),
            group,
            db_name: text(&db_name),
            display_name: text(&display_name),
        }),
        R::AddObject {
            kind,
            group,
            id,
            attrs,
            enum_values,
        } => Box::new(AddObject {
            kind: kind_of(&kind)?,
            id: text(&id),
            group,
            enum_values,
            attrs: object_attrs(&attrs)?,
        }),
        R::SetLayoutColor { .. } | R::SetLayoutTextColor { .. } => {
            return Err(bad("a Layout colour needs the active Layout".to_string()))
        }
        R::EditObject { id, attrs } => Box::new(EditObject {
            id,
            attrs: object_attrs(&attrs)?,
        }),
        R::DeleteObject {
            id,
            remove_references,
        } => Box::new(DeleteObject {
            id,
            remove_references,
        }),
        R::MoveObject { id, to } => Box::new(MoveObject { id, to }),
        R::SetEnumValue {
            enum_id,
            key,
            value,
            display_name,
        } => Box::new(SetEnumValue {
            enum_id,
            key,
            value: text(&value),
            display_name: text(&display_name),
        }),
        R::DeleteEnumValue { enum_id, key } => Box::new(DeleteEnumValue { enum_id, key }),
        R::AddField {
            table,
            id,
            ty,
            attrs,
        } => Box::new(AddField {
            table,
            id,
            ty,
            edits: field_edits(&attrs)?,
        }),
        R::EditField { table, id, attrs } => Box::new(EditField {
            table,
            id,
            edits: field_edits(&attrs)?,
        }),
        R::DeleteField { table, id } => Box::new(DeleteField { table, id }),
        R::SetPrimaryKey { table, fields } => Box::new(SetPrimaryKey { table, fields }),
        R::AddUnique {
            table,
            id,
            fields,
            db_name,
        } => Box::new(AddUnique {
            table,
            id,
            fields,
            db_name: text(&db_name),
        }),
        R::AddIndex {
            table,
            id,
            fields,
            unique,
            db_name,
        } => Box::new(AddIndex {
            table,
            id,
            fields,
            unique,
            db_name: text(&db_name),
        }),
        R::AddCheck {
            table,
            id,
            expression,
            db_name,
        } => Box::new(AddCheck {
            table,
            id,
            expression,
            db_name: text(&db_name),
        }),
        R::DeleteConstraint { table, kind, id } => Box::new(DeleteConstraint {
            table,
            kind: constraint_kind(&kind)?,
            id,
        }),
        R::AddForeignKey {
            table,
            id,
            fields,
            references,
            references_fields,
            on_delete,
            on_update,
            db_name,
            create_missing,
        } => Box::new(AddForeignKey {
            table,
            id,
            fields,
            references,
            references_fields,
            on_delete: text(&on_delete),
            on_update: text(&on_update),
            db_name: text(&db_name),
            create_missing,
        }),
        R::EditForeignKey {
            table,
            id,
            on_delete,
            on_update,
        } => Box::new(EditForeignKey {
            table,
            id,
            on_delete: Some(text(&on_delete)),
            on_update: Some(text(&on_update)),
        }),
        R::AddGroup {
            id,
            parent,
            display_name,
        } => Box::new(AddGroup {
            id: id.unwrap_or_default(),
            parent,
            display_name: text(&display_name),
            comment: None,
            color: None,
        }),
        R::EditGroup { id, attrs } => Box::new(EditGroup {
            id,
            edits: group_edits(&attrs)?,
        }),
        R::DeleteGroup {
            id,
            delete_contents,
            remove_references,
        } => Box::new(DeleteGroup {
            id,
            contents: if delete_contents {
                GroupContents::Delete { remove_references }
            } else {
                GroupContents::MoveToParent
            },
        }),
        R::BulkEditObjects { ids, attrs } => Box::new(BulkEditObjects {
            ids,
            attrs: object_attrs(&attrs)?,
        }),
        R::BulkEditFields { targets, attrs } => Box::new(BulkEditFields {
            targets: targets.into_iter().map(|t| (t.table, t.field)).collect(),
            edits: field_edits(&attrs)?,
        }),
        R::BulkMoveObjects { ids, to } => Box::new(BulkMoveObjects { ids, to }),
        R::BulkDeleteObjects {
            ids,
            remove_references,
        } => Box::new(BulkDeleteObjects {
            ids,
            remove_references,
        }),
    })
}

fn find_group<'a>(
    groups: impl Iterator<Item = (&'a String, &'a kpdb_core::model::Group)>,
    id: &str,
) -> Option<&'a kpdb_core::model::Group> {
    for (gid, g) in groups {
        if gid == id {
            return Some(g);
        }
        if let Some(found) = find_group(g.groups.iter(), id) {
            return Some(found);
        }
    }
    None
}

fn count_groups(g: &kpdb_core::model::Group) -> u32 {
    g.groups.values().map(|c| 1 + count_groups(c)).sum()
}

fn attr_value(key: &str, label: &str, value: Option<String>, multiline: bool) -> AttrValue {
    AttrValue {
        key: key.into(),
        label: label.into(),
        value,
        multiline,
    }
}

fn joined(v: &[String]) -> Option<String> {
    (!v.is_empty()).then(|| v.join(", "))
}

fn field_inspector(f: &kpdb_core::view::FieldView, pk: &[String]) -> FieldInspector {
    let (default_kind, default_text) = match &f.default {
        None => ("none", None),
        Some(d) => match (&d.value, &d.expression, &d.sequence) {
            (Some(v), ..) => (
                "value",
                Some(match v {
                    Literal::Bool(b) => b.to_string(),
                    Literal::Int(i) => i.to_string(),
                    Literal::Float(x) => x.to_string(),
                    Literal::Str(s) => s.clone(),
                }),
            ),
            (_, Some(e), _) => ("expression", Some(e.clone())),
            (_, _, Some(s)) => ("sequence", Some(s.clone())),
            _ => ("none", None),
        },
    };
    FieldInspector {
        id: f.id.clone(),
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
        default_kind: default_kind.into(),
        default_text,
        db_name: f.db_name.clone(),
        display_name: f.display_name.clone(),
        comment: f.comment.clone(),
        primary_key: pk.contains(&f.id),
    }
}

fn inspector(s: &Session, id: &str) -> Option<Inspector> {
    let out = |kind: &str,
               group: Option<String>,
               db: Option<String>,
               display: String,
               comment: Option<String>| Inspector {
        id: id.to_string(),
        kind: kind.into(),
        group,
        db_name: db,
        display_name: display,
        comment,
        color: None,
        text_color: None,
        attrs: Vec::new(),
        table: None,
        enum_values: Vec::new(),
        child_groups: 0,
        child_objects: 0,
    };
    macro_rules! head {
        ($h:expr) => {
            out(
                $h.kind,
                $h.group.clone(),
                Some($h.db_name.clone()),
                $h.display_name.clone(),
                $h.comment.clone(),
            )
        };
    }
    Some(match s.project().show(id)? {
        Shown::Table(t) => {
            let mut i = out(
                t.kind,
                t.group.clone(),
                Some(t.db_name.clone()),
                t.display_name.clone(),
                t.comment.clone(),
            );
            let row = |c: &kpdb_core::view::UniqueView| ConstraintRow {
                id: c.id.clone(),
                fields: c.fields.clone(),
                unique: false,
                expression: None,
                db_name: c.db_name.clone(),
            };
            i.table = Some(TableInspector {
                fields: t
                    .fields
                    .iter()
                    .map(|f| field_inspector(f, &t.primary_key))
                    .collect(),
                primary_key: t.primary_key.clone(),
                unique: t.unique.iter().map(row).collect(),
                indexes: t
                    .indexes
                    .iter()
                    .map(|c| ConstraintRow {
                        id: c.id.clone(),
                        fields: c.fields.clone(),
                        unique: c.unique,
                        expression: None,
                        db_name: c.db_name.clone(),
                    })
                    .collect(),
                checks: t
                    .checks
                    .iter()
                    .map(|c| ConstraintRow {
                        id: c.id.clone(),
                        fields: Vec::new(),
                        unique: false,
                        expression: Some(c.expression.clone()),
                        db_name: c.db_name.clone(),
                    })
                    .collect(),
                foreign_keys: t
                    .foreign_keys
                    .iter()
                    .map(|f| ForeignKeyRow {
                        id: f.id.clone(),
                        fields: f.fields.clone(),
                        references: f.references.clone(),
                        references_fields: f.references_fields.clone(),
                        on_delete: f.on_delete.clone(),
                        on_update: f.on_update.clone(),
                        db_name: f.db_name.clone(),
                    })
                    .collect(),
            });
            i
        }
        Shown::View(v) => {
            let mut i = head!(v.head);
            i.attrs = vec![
                attr_value("definition", "Definition", v.definition, true),
                attr_value("depends_on", "Depends on", joined(&v.depends_on), false),
            ];
            i
        }
        Shown::Procedure(v) => {
            let mut i = head!(v.head);
            i.attrs = vec![attr_value("definition", "Definition", v.definition, true)];
            i
        }
        Shown::Trigger(v) => {
            let mut i = head!(v.head);
            i.attrs = vec![
                attr_value("table", "Table", Some(v.table), false),
                attr_value("timing", "Timing", v.timing, false),
                attr_value("events", "Events", joined(&v.events), false),
                attr_value("definition", "Definition", v.definition, true),
            ];
            i
        }
        Shown::Sequence(v) => {
            let mut i = head!(v.head);
            let n = |x: Option<i64>| x.map(|x| x.to_string());
            i.attrs = vec![
                attr_value("start", "Start", n(v.start), false),
                attr_value("increment", "Increment", n(v.increment), false),
                attr_value("min_value", "Min value", n(v.min_value), false),
                attr_value("max_value", "Max value", n(v.max_value), false),
                attr_value("cycle", "Cycle", v.cycle.map(|c| c.to_string()), false),
            ];
            i
        }
        Shown::Enum(v) => {
            let mut i = head!(v.head);
            i.enum_values = v
                .values
                .iter()
                .map(|e| EnumValueRow {
                    key: e.id.clone(),
                    value: e.value.clone(),
                    display_name: e.display_name.clone(),
                })
                .collect();
            i
        }
        Shown::Group(g) => {
            let group = find_group(s.project().manifest.groups.iter(), id);
            let mut i = out(
                "group",
                g.parent.clone(),
                None,
                g.display_name.clone(),
                g.comment.clone(),
            );
            i.color = group.and_then(|g| g.color.clone());
            i.child_groups = group.map(count_groups).unwrap_or(0);
            i.child_objects = s
                .project()
                .list(None)
                .objects
                .iter()
                .filter(|o| o.group_path.iter().any(|p| p == id))
                .count() as u32;
            i
        }
        Shown::Field(_) => return None,
    })
}

pub(crate) fn reference_kind(k: ReferenceKind) -> &'static str {
    match k {
        ReferenceKind::ForeignKey => "foreign_key",
        ReferenceKind::ViewDependency => "view_dependency",
        ReferenceKind::Trigger => "trigger",
        ReferenceKind::EnumField => "enum_field",
        ReferenceKind::SequenceDefault => "sequence_default",
        ReferenceKind::Layout => "layout",
    }
}

fn impact(s: &Session, id: &str) -> Option<Impact> {
    let listing = s.project().list(None);
    let inside: Vec<&str> = if listing.groups.iter().any(|g| g.id == id) {
        listing
            .objects
            .iter()
            .filter(|o| o.group_path.iter().any(|p| p == id))
            .map(|o| o.id.as_str())
            .collect()
    } else if listing.objects.iter().any(|o| o.id == id) {
        vec![id]
    } else {
        return None;
    };
    let is_group = inside.first() != Some(&id) || listing.groups.iter().any(|g| g.id == id);
    let references = inside
        .iter()
        .flat_map(|o| s.impact(o))
        // references among the Objects being deleted do not matter
        .filter(|r| !is_group || !inside.contains(&r.owner.as_str()))
        .map(|r| ReferenceDto {
            kind: reference_kind(r.kind).into(),
            from: r.from,
            owner: r.owner,
            removable: r.removable,
        })
        .collect();
    Some(Impact {
        id: id.into(),
        references,
        contained_objects: if is_group { inside.len() as u32 } else { 0 },
    })
}

impl AppCore {
    /// The first of `group`, `group_2`, `group_3`... that no Group or Object
    /// of the Project has.
    pub(crate) fn free_group_id(s: &Session) -> String {
        let objects: std::collections::HashSet<String> = s
            .project()
            .list(None)
            .objects
            .iter()
            .map(|o| o.id.clone())
            .collect();
        let taken = |id: &str| {
            objects.contains(id) || find_group(s.project().manifest.groups.iter(), id).is_some()
        };
        (1u32..)
            .map(|n| {
                if n == 1 {
                    "group".to_string()
                } else {
                    format!("group_{n}")
                }
            })
            .find(|id| !taken(id))
            .expect("some number is free")
    }

    /// Apply an edit as one undoable step.
    pub fn edit(&self, req: EditRequest) -> Result<ChangeEvent, CommandError> {
        if let EditRequest::SetLayoutColor { id, color } = &req {
            return self.with(|s| {
                let layout = Self::edit_layout(s);
                let cmd = kpdb_core::command::SetLayoutColor::new(&layout, id, color.as_deref());
                let applied = s.apply(&cmd).map_err(Self::rejected)?;
                Ok(self.event(s, applied.changed_ids, false))
            })?;
        }
        if let EditRequest::SetLayoutTextColor { id, color } = &req {
            return self.with(|s| {
                let layout = Self::edit_layout(s);
                let cmd =
                    kpdb_core::command::SetLayoutTextColor::new(&layout, id, color.as_deref());
                let applied = s.apply(&cmd).map_err(Self::rejected)?;
                Ok(self.event(s, applied.changed_ids, false))
            })?;
        }
        if let EditRequest::AddGroup {
            id: None,
            parent,
            display_name,
        } = &req
        {
            return self.with(|s| {
                let req = EditRequest::AddGroup {
                    id: Some(Self::free_group_id(s)),
                    parent: parent.clone(),
                    display_name: display_name.clone(),
                };
                let cmd = command(req)?;
                let applied = s.apply(cmd.as_ref()).map_err(Self::rejected)?;
                Ok(self.event(s, applied.changed_ids, false))
            })?;
        }
        let cmd = command(req)?;
        self.with(|s| {
            let applied = s.apply(cmd.as_ref()).map_err(Self::rejected)?;
            Ok(self.event(s, applied.changed_ids, false))
        })?
    }

    /// Everything the inspector edits for an Object or Group.
    pub fn inspector(&self, id: &str) -> Result<Inspector, CommandError> {
        self.with(|s| {
            let mut i = inspector(s, id)?;
            if i.kind != "group" {
                i.color = s.layout().nodes.get(id).and_then(|n| n.color.clone());
            }
            i.text_color = s.layout().nodes.get(id).and_then(|n| n.text_color.clone());
            Some(i)
        })?
        .ok_or_else(|| error(NOT_FOUND, &format!("no Object or Group `{id}`")))
    }

    /// What deleting an Object or Group would affect.
    pub fn impact(&self, id: &str) -> Result<Impact, CommandError> {
        self.with(|s| impact(s, id))?
            .ok_or_else(|| error(NOT_FOUND, &format!("no Object or Group `{id}`")))
    }

    /// Files whose content on disk is no longer what the app loaded or wrote.
    pub fn changed_on_disk(&self) -> Result<Vec<String>, CommandError> {
        self.with(|s| s.changed_on_disk())
    }

    /// Save even over files that changed on disk. Call only after the user
    /// confirmed (see `save`, which refuses with `KP1502`).
    pub fn save_overwriting(&self) -> Result<ChangeEvent, CommandError> {
        self.with(|s| {
            s.save_overwriting().map_err(save_error)?;
            Ok(self.event(s, Vec::new(), false))
        })?
    }

    /// A setting of the app (not of any Project): see `settings::Settings`.
    /// Known keys: `autosave` (bool).
    pub fn get_setting(&self, key: &str) -> Option<serde_json::Value> {
        self.settings().get(key)
    }

    pub fn set_setting(&self, key: &str, value: serde_json::Value) -> Result<(), CommandError> {
        self.settings().set(key, &value).map_err(|e| {
            error(
                SETTINGS_WRITE,
                &format!("cannot save the setting `{key}`: {e}"),
            )
        })
    }
}

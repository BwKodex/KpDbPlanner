//! Commands for every Object kind other than the Table-specific ones: add
//! and edit views, procedures, triggers, sequences and enums (and Tables'
//! plain attributes), and edit enum values.

use toml_edit::{value, Table, Value};

use super::constraint::str_array;
use super::edit::{diag, insert_table, table_at_mut, unsupported};
use super::field::set_or_remove;
use super::{codes, Command, Tx};
use crate::diagnostic::Diagnostic;
use crate::model::{Manifest, ObjectKind};

/// One attribute of an Object. `None` removes it. Which attributes apply
/// depends on the kind: `Definition` on views, procedures and triggers;
/// `DependsOn` on views; `Table`, `Timing`, `Events` on triggers; the
/// numeric ones and `Cycle` on sequences.
#[derive(Debug, Clone, PartialEq)]
pub enum ObjectAttr {
    DbName(Option<String>),
    DisplayName(Option<String>),
    Comment(Option<String>),
    Definition(Option<String>),
    DependsOn(Vec<String>),
    Table(String),
    Timing(Option<String>),
    Events(Vec<String>),
    Start(Option<i64>),
    Increment(Option<i64>),
    MinValue(Option<i64>),
    MaxValue(Option<i64>),
    Cycle(Option<bool>),
}

impl ObjectAttr {
    fn applies_to(&self, kind: ObjectKind) -> bool {
        use ObjectAttr::*;
        use ObjectKind as K;
        match self {
            DbName(_) | DisplayName(_) | Comment(_) => true,
            Definition(_) => matches!(kind, K::View | K::Procedure | K::Trigger),
            DependsOn(_) => kind == K::View,
            Table(_) | Timing(_) | Events(_) => kind == K::Trigger,
            Start(_) | Increment(_) | MinValue(_) | MaxValue(_) | Cycle(_) => kind == K::Sequence,
        }
    }

    fn key_and_value(&self) -> (&'static str, Option<Value>) {
        use ObjectAttr::*;
        let s = |v: &Option<String>| v.as_deref().map(Value::from);
        let n = |v: &Option<i64>| v.map(Value::from);
        let list = |v: &Vec<String>| (!v.is_empty()).then(|| str_array(v));
        match self {
            DbName(v) => ("db_name", s(v)),
            DisplayName(v) => ("display_name", s(v)),
            Comment(v) => ("comment", s(v)),
            Definition(v) => ("definition", s(v)),
            DependsOn(v) => ("depends_on", list(v)),
            Table(v) => ("table", Some(Value::from(v.as_str()))),
            Timing(v) => ("timing", s(v)),
            Events(v) => ("events", list(v)),
            Start(v) => ("start", n(v)),
            Increment(v) => ("increment", n(v)),
            MinValue(v) => ("min_value", n(v)),
            MaxValue(v) => ("max_value", n(v)),
            Cycle(v) => ("cycle", v.map(Value::from)),
        }
    }
}

/// The kind and Group of the Object `id`.
pub(super) fn locate(m: &Manifest, id: &str) -> Option<(ObjectKind, Option<String>)> {
    let kind = m.objects().into_iter().find(|(i, _)| *i == id)?.1;
    let group = match kind {
        ObjectKind::Table => m.tables[id].group.clone(),
        ObjectKind::View => m.views[id].group.clone(),
        ObjectKind::Procedure => m.procedures[id].group.clone(),
        ObjectKind::Trigger => m.triggers[id].group.clone(),
        ObjectKind::Sequence => m.sequences[id].group.clone(),
        ObjectKind::Enum => m.enums[id].group.clone(),
    };
    Some((kind, group))
}

pub(super) fn no_object(id: &str) -> Diagnostic {
    diag(
        codes::NOT_FOUND,
        format!("no Object with Id `{id}`"),
        Some(id.to_string()),
    )
}

fn apply_attrs(
    t: &mut Table,
    id: &str,
    kind: ObjectKind,
    attrs: &[ObjectAttr],
) -> Result<(), Diagnostic> {
    for a in attrs {
        if !a.applies_to(kind) {
            return Err(diag(
                codes::WRONG_KIND,
                format!("`{id}` is a {}; {a:?} does not apply to it", kind.as_str()),
                Some(id.to_string()),
            ));
        }
        let (k, v) = a.key_and_value();
        set_or_remove(t, k, v);
    }
    Ok(())
}

/// Add an Object of any kind. Without an `id` it defaults from the db name
/// or display name. `group` is a Group Id; `None` is the root.
#[derive(Debug, Clone)]
pub struct AddObject {
    pub kind: ObjectKind,
    pub id: Option<String>,
    pub group: Option<String>,
    /// Keys of the initial values of an enum (an enum needs at least one).
    pub enum_values: Vec<String>,
    pub attrs: Vec<ObjectAttr>,
}

impl Command for AddObject {
    fn apply(&self, tx: &mut Tx<'_>) -> Result<Vec<String>, Diagnostic> {
        let name = self.attrs.iter().find_map(|a| match a {
            ObjectAttr::DbName(Some(n)) | ObjectAttr::DisplayName(Some(n)) => Some(n.as_str()),
            _ => None,
        });
        let id = match &self.id {
            Some(id) => id.clone(),
            None => tx.suggest_id(name.unwrap_or(self.kind.as_str())),
        };
        if tx
            .project()
            .manifest
            .objects()
            .iter()
            .any(|(i, _)| *i == id)
        {
            return Err(diag(
                codes::ALREADY_EXISTS,
                format!("an Object with Id `{id}` already exists"),
                Some(id),
            ));
        }
        let section = self.kind.section();
        let file = tx.group_file(self.group.as_deref())?;
        let mut t = Table::new();
        if !tx.is_split() {
            if let Some(g) = &self.group {
                t.insert("group", value(g.as_str()));
            }
        }
        apply_attrs(&mut t, &id, self.kind, &self.attrs)?;
        tx.insert_table(&file, &[section], &id, t, &[&[section]])?;
        for key in &self.enum_values {
            tx.insert_table(
                &file,
                &[section, &id, "values"],
                key,
                Table::new(),
                &[&[section, &id, "values"], &[section, &id]],
            )?;
        }
        tx.order_add(section, &id)?;
        tx.check_reserved(&id);
        Ok(vec![id])
    }
}

/// Change attributes of any Object. Its Id never changes.
#[derive(Debug, Clone)]
pub struct EditObject {
    pub id: String,
    pub attrs: Vec<ObjectAttr>,
}

impl Command for EditObject {
    fn apply(&self, tx: &mut Tx<'_>) -> Result<Vec<String>, Diagnostic> {
        edit_object(tx, &self.id, &self.attrs)?;
        Ok(vec![self.id.clone()])
    }
}

pub(super) fn edit_object(
    tx: &mut Tx<'_>,
    id: &str,
    attrs: &[ObjectAttr],
) -> Result<(), Diagnostic> {
    let (kind, group) = locate(&tx.project().manifest, id).ok_or_else(|| no_object(id))?;
    let file = tx.group_file(group.as_deref())?;
    let t = table_at_mut(
        tx.doc_at(&file, &[kind.section(), id])?,
        &[kind.section(), id],
    )
    .ok_or_else(|| unsupported(&format!("Object `{id}`")))?;
    apply_attrs(t, id, kind, attrs)
}

fn enum_not_found(id: &str) -> Diagnostic {
    diag(
        codes::NOT_FOUND,
        format!("no enum with Id `{id}`"),
        Some(id.to_string()),
    )
}

/// Add an enum value, or replace the value and display name of an existing
/// one. `value: None` means the database stores the key itself.
#[derive(Debug, Clone)]
pub struct SetEnumValue {
    pub enum_id: String,
    pub key: String,
    pub value: Option<String>,
    pub display_name: Option<String>,
}

impl Command for SetEnumValue {
    fn apply(&self, tx: &mut Tx<'_>) -> Result<Vec<String>, Diagnostic> {
        let e = tx
            .project()
            .manifest
            .enums
            .get(&self.enum_id)
            .ok_or_else(|| enum_not_found(&self.enum_id))?;
        let exists = e.values.contains_key(&self.key);
        let file = tx.group_file(e.group.as_deref())?;
        let id = self.enum_id.as_str();
        let doc = tx.doc_at(&file, &["enums", id])?;
        if exists {
            let t = table_at_mut(doc, &["enums", id, "values", &self.key])
                .ok_or_else(|| unsupported(&format!("enum value `{id}.{}`", self.key)))?;
            set_or_remove(t, "value", self.value.as_deref().map(Value::from));
            set_or_remove(
                t,
                "display_name",
                self.display_name.as_deref().map(Value::from),
            );
        } else {
            let mut t = Table::new();
            if let Some(v) = &self.value {
                t.insert("value", value(v.as_str()));
            }
            if let Some(v) = &self.display_name {
                t.insert("display_name", value(v.as_str()));
            }
            insert_table(
                doc,
                &["enums", id, "values"],
                &self.key,
                t,
                &[&["enums", id, "values"], &["enums", id]],
            )?;
        }
        Ok(vec![format!("{id}.{}", self.key)])
    }
}

/// Delete an enum value. Rejected while the enum is otherwise invalid; Fields
/// refer to the enum, not to single values.
#[derive(Debug, Clone)]
pub struct DeleteEnumValue {
    pub enum_id: String,
    pub key: String,
}

impl Command for DeleteEnumValue {
    fn apply(&self, tx: &mut Tx<'_>) -> Result<Vec<String>, Diagnostic> {
        let e = tx
            .project()
            .manifest
            .enums
            .get(&self.enum_id)
            .ok_or_else(|| enum_not_found(&self.enum_id))?;
        let file = tx.group_file(e.group.as_deref())?;
        let path = format!("{}.{}", self.enum_id, self.key);
        match table_at_mut(
            tx.doc_at(&file, &["enums", &self.enum_id])?,
            &["enums", &self.enum_id, "values"],
        ) {
            Some(vals) if vals.contains_key(&self.key) => {
                vals.remove(&self.key);
                Ok(vec![path])
            }
            _ => Err(diag(
                codes::NOT_FOUND,
                format!("enum `{}` has no value `{}`", self.enum_id, self.key),
                Some(path),
            )),
        }
    }
}

//! Applying the merge changes of a Plan (updates, removals, renames) inside
//! the same Tx as its additions, so the whole re-import is one undo step.
//!
//! An Object's parts are addressed as the merge names them: element
//! `field:<id>` is `[tables.<object>.fields.<id>]`, and an attribute name
//! with dots (`default.value`, `native.postgresql`) is a nested table.

use std::collections::BTreeMap;

use toml_edit::{Item, Table, Value};

use super::{Change, Plan, SourceRef};
use crate::command::{
    diag, locate, put_tree, rebase_layouts, set_value, table_at_mut, take_tree, unsupported,
    Command, MoveObject, Tx,
};
use crate::diagnostic::Diagnostic;
use crate::merge::{Attrs, Edit, Val};
use crate::model::ObjectKind;

/// The TOML path of element `element` of Object `id`: its parent table and
/// its own key (`None` for the Object itself).
fn element_path(
    section: &str,
    id: &str,
    element: &str,
) -> Result<(Vec<String>, Option<String>), Diagnostic> {
    let mut parent = vec![section.to_string(), id.to_string()];
    if element.is_empty() {
        return Ok((parent, None));
    }
    let (kind, key) = element.split_once(':').unwrap_or((element, ""));
    let sub = match kind {
        "field" => "fields",
        "unique" => "unique",
        "index" => "indexes",
        "check" => "checks",
        "fk" => "foreign_keys",
        "value" => "values",
        other => {
            return Err(diag(
                crate::import::codes::PLAN_REJECTED,
                format!("unknown element `{other}` in an update of `{id}`"),
                Some(id.to_string()),
            ))
        }
    };
    parent.push(sub.to_string());
    Ok((parent, Some(key.to_string())))
}

fn toml_value(v: &Val) -> Value {
    match v {
        Val::Str(s) => Value::from(s.as_str()),
        Val::Int(i) => Value::from(*i),
        Val::Float(x) => Value::from(*x),
        Val::Bool(b) => Value::from(*b),
        Val::List(l) => {
            let mut a = toml_edit::Array::new();
            for s in l {
                a.push(s.as_str());
            }
            Value::Array(a)
        }
    }
}

/// Set `segs` (a dotted attribute) in `t`, creating nested tables.
fn put(t: &mut Table, segs: &[&str], v: &Val) -> Result<(), Diagnostic> {
    match segs {
        [] => Ok(()),
        [last] => {
            set_value(t, last, toml_value(v));
            Ok(())
        }
        [first, rest @ ..] => {
            if !t.contains_key(first) {
                t.insert(first, Item::Table(Table::new()));
            }
            let sub = t
                .get_mut(first)
                .and_then(Item::as_table_mut)
                .ok_or_else(|| unsupported(&format!("`{first}`")))?;
            put(sub, rest, v)
        }
    }
}

/// Remove `segs` from `t`; nested tables left empty go too.
fn take(t: &mut Table, segs: &[&str]) {
    match segs {
        [] => {}
        [last] => {
            t.remove(last);
        }
        [first, rest @ ..] => {
            if let Some(sub) = t.get_mut(first).and_then(Item::as_table_mut) {
                take(sub, rest);
                if sub.is_empty() {
                    t.remove(first);
                }
            }
        }
    }
}

fn new_table(attrs: &Attrs) -> Result<Table, Diagnostic> {
    let mut t = Table::new();
    for (a, v) in attrs {
        let segs: Vec<&str> = a.split('.').collect();
        put(&mut t, &segs, v)?;
    }
    Ok(t)
}

fn section_and_group(
    tx: &Tx<'_>,
    id: &str,
) -> Result<(&'static str, Option<String>, ObjectKind), Diagnostic> {
    let (kind, group) = locate(&tx.project().manifest, id).ok_or_else(|| {
        diag(
            crate::import::codes::PLAN_REJECTED,
            format!("no Object with Id `{id}` to update"),
            Some(id.to_string()),
        )
    })?;
    Ok((kind.section(), group, kind))
}

fn update(tx: &mut Tx<'_>, id: &str, edits: &[Edit]) -> Result<(), Diagnostic> {
    let (section, group, _) = section_and_group(tx, id)?;
    let file = tx.group_file(group.as_deref())?;
    for e in edits {
        match e {
            Edit::Set {
                element, attr, to, ..
            } => {
                let (mut path, key) = element_path(section, id, element)?;
                path.extend(key);
                let refs: Vec<&str> = path.iter().map(String::as_str).collect();
                let t = table_at_mut(tx.doc_at(&file, &refs)?, &refs)
                    .ok_or_else(|| unsupported(&format!("`{}`", path.join("."))))?;
                let segs: Vec<&str> = attr.split('.').collect();
                match to {
                    Some(v) => put(t, &segs, v)?,
                    None => take(t, &segs),
                }
            }
            Edit::AddElement { element, attrs } => {
                let (parent, key) = element_path(section, id, element)?;
                let Some(key) = key else { continue };
                let refs: Vec<&str> = parent.iter().map(String::as_str).collect();
                let anchors: [&[&str]; 2] = [&refs, &refs[..2]];
                tx.insert_table(&file, &refs, &key, new_table(attrs)?, &anchors)?;
            }
            Edit::RemoveElement { element } => {
                let (parent, key) = element_path(section, id, element)?;
                let Some(key) = key else { continue };
                let refs: Vec<&str> = parent.iter().map(String::as_str).collect();
                if let Some(t) = table_at_mut(tx.doc_at(&file, &refs)?, &refs) {
                    t.remove(&key);
                }
            }
        }
    }
    Ok(())
}

fn relink(tx: &mut Tx<'_>, id: &str, src: &SourceRef) -> Result<(), Diagnostic> {
    let (section, group, _) = section_and_group(tx, id)?;
    let file = tx.group_file(group.as_deref())?;
    let t = table_at_mut(tx.doc_at(&file, &[section, id])?, &[section, id])
        .ok_or_else(|| unsupported(&format!("Object `{id}`")))?;
    if !t.contains_key("source") {
        t.insert("source", Item::Table(Table::new()));
    }
    let s = t
        .get_mut("source")
        .and_then(Item::as_table_mut)
        .ok_or_else(|| unsupported(&format!("the source of `{id}`")))?;
    set_value(s, "source", Value::from(src.source.as_str()));
    set_value(s, "dialect", Value::from(src.dialect.as_str()));
    match &src.schema {
        Some(sc) => set_value(s, "schema", Value::from(sc.as_str())),
        None => {
            s.remove("schema");
        }
    }
    set_value(s, "db_name", Value::from(src.db_name.as_str()));
    Ok(())
}

/// Move Object `id` to Group `to`. A Group the Plan itself adds is not in the
/// Project the Tx sees, so [`MoveObject`] cannot name it; move by hand then.
fn move_to(
    tx: &mut Tx<'_>,
    id: &str,
    to: Option<&str>,
    new_groups: &BTreeMap<String, Vec<String>>,
) -> Result<(), Diagnostic> {
    let Some(chain) = to.and_then(|g| new_groups.get(g)) else {
        MoveObject {
            id: id.to_string(),
            to: to.map(String::from),
        }
        .apply(tx)?;
        return Ok(());
    };
    let (section, from, _) = section_and_group(tx, id)?;
    let active = tx.active_layout().map(String::from);
    rebase_layouts(tx, id, to, active.as_deref())?;
    if tx.is_split() {
        let src = tx.group_file(from.as_deref())?;
        let dest = format!("{}/{}", chain.join("/"), crate::split::GROUP_FILE);
        let tree = take_tree(tx.doc_at(&src, &[section, id])?, &[section], id)?;
        put_tree(tx, &dest, &[section], id, tree, &[&[section]])?;
    } else {
        let file = tx.manifest_file().to_string();
        let t = table_at_mut(tx.doc_at(&file, &[section, id])?, &[section, id])
            .ok_or_else(|| unsupported(&format!("Object `{id}`")))?;
        set_value(t, "group", Value::from(to.unwrap_or_default()));
    }
    Ok(())
}

/// Apply removals, updates, renames and the Group moves they cause. New
/// Groups already exist (the caller adds them first).
pub(super) fn apply(
    tx: &mut Tx<'_>,
    plan: &Plan,
    new_groups: &BTreeMap<String, Vec<String>>,
    changed: &mut Vec<String>,
) -> Result<(), Diagnostic> {
    for c in &plan.changes {
        match c {
            Change::UpdateObject { id, edits } => {
                update(tx, id, edits)?;
                changed.push(id.clone());
            }
            Change::RelinkObject { id, source, .. } => {
                relink(tx, id, source)?;
                changed.push(id.clone());
            }
            _ => {}
        }
    }
    for c in &plan.changes {
        if let Change::RemoveObject { id } = c {
            // The planner checked that nothing the merge keeps still uses it.
            let (section, group, _) = section_and_group(tx, id)?;
            let file = tx.group_file(group.as_deref())?;
            let sec = table_at_mut(tx.doc_at(&file, &[section, id])?, &[section])
                .ok_or_else(|| unsupported(&format!("Object `{id}`")))?;
            sec.remove(id);
            tx.order_remove(section, id)?;
            changed.push(id.clone());
        }
    }
    for c in &plan.changes {
        if let Change::RelinkObject {
            id,
            group,
            move_group: true,
            ..
        } = c
        {
            move_to(tx, id, group.as_deref(), new_groups)?;
        }
    }
    Ok(())
}

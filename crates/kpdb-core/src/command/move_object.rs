//! Moving Objects between Groups.

use super::edit::{set_value, table_at_mut, unsupported};
use super::layout::rebase_layouts_many;
use super::object::{locate, no_object};
use super::tree::{put_tree, take_tree};
use super::{Command, Tx};
use crate::diagnostic::Diagnostic;

/// Move one Object to a Group (`None`: the Project root). The Id never
/// changes, so every reference stays valid. In a single-file Project only the
/// `group` key changes; in split storage the Object's whole content moves from
/// one `group.toml` to the other in the same step.
#[derive(Debug, Clone)]
pub struct MoveObject {
    pub id: String,
    pub to: Option<String>,
}

pub(super) fn move_object(tx: &mut Tx<'_>, id: &str, to: Option<&str>) -> Result<(), Diagnostic> {
    move_objects(tx, &[id], to)
}

/// Move every Object in `ids` to `to`, resolving each Layout once for the
/// whole set (see [`rebase_layouts_many`]).
pub(super) fn move_objects<S: AsRef<str>>(
    tx: &mut Tx<'_>,
    ids: &[S],
    to: Option<&str>,
) -> Result<(), Diagnostic> {
    let mut todo = Vec::new();
    for id in ids {
        let id = id.as_ref();
        let (kind, from) = locate(&tx.project().manifest, id).ok_or_else(|| no_object(id))?;
        tx.group_file(to)?; // also checks that the Group exists
        if from.as_deref() != to {
            todo.push((id, kind, from));
        }
    }
    let moving: Vec<&str> = todo.iter().map(|(id, _, _)| *id).collect();
    let active = tx.active_layout().map(String::from);
    rebase_layouts_many(tx, &moving, to, active.as_deref())?;
    for (id, kind, from) in todo {
        let dest = tx.group_file(to)?;
        let section = kind.section();
        if tx.is_split() {
            let src = tx.group_file(from.as_deref())?;
            let tree = take_tree(tx.doc_at(&src, &[section, id])?, &[section], id)?;
            put_tree(tx, &dest, &[section], id, tree, &[&[section]])?;
        } else {
            let t = table_at_mut(tx.doc_at(&dest, &[section, id])?, &[section, id])
                .ok_or_else(|| unsupported(&format!("Object `{id}`")))?;
            match to {
                Some(g) => set_value(t, "group", toml_edit::Value::from(g)),
                None => {
                    t.remove("group");
                }
            }
        }
    }
    Ok(())
}

impl Command for MoveObject {
    fn apply(&self, tx: &mut Tx<'_>) -> Result<Vec<String>, Diagnostic> {
        move_object(tx, &self.id, self.to.as_deref())?;
        Ok(vec![self.id.clone()])
    }
}

/// Move many Objects to one Group as a single undoable step.
#[derive(Debug, Clone)]
pub struct BulkMoveObjects {
    pub ids: Vec<String>,
    pub to: Option<String>,
}

impl Command for BulkMoveObjects {
    fn apply(&self, tx: &mut Tx<'_>) -> Result<Vec<String>, Diagnostic> {
        move_objects(tx, &self.ids, self.to.as_deref())?;
        Ok(self.ids.clone())
    }
}

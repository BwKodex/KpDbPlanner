//! Impact lists and deleting Objects together with their inbound references.

use std::collections::BTreeSet;

use toml_edit::Item;

use super::edit::{diag, table_at_mut, unsupported};
use super::object::{locate, no_object};
use super::session::IdReservations;
use super::{codes, Command, Tx};
use crate::diagnostic::Diagnostic;
use crate::project::Project;

/// What kind of thing refers to an Object.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReferenceKind {
    /// A foreign key of another Table. Removable (the key is deleted).
    ForeignKey,
    /// A view lists the Object in `depends_on`. Removable.
    ViewDependency,
    /// A trigger fires on the Table. Removable (the trigger is deleted too).
    Trigger,
    /// A Field uses the enum. Not removable by a delete; change the Field.
    EnumField,
    /// A Field default takes values from the sequence. Removable (the
    /// default is dropped).
    SequenceDefault,
    /// A Layout (or Baseline) still refers to the Id, as reported by the
    /// session's [`IdReservations`]. Informational: never blocks a delete.
    Layout,
}

/// One thing that refers to an Object.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reference {
    pub kind: ReferenceKind,
    /// Where the reference is: `table.foreign_key`, a view or trigger Id,
    /// `table.field`, or the description a reservation gave.
    pub from: String,
    /// The Object that holds the reference (empty for a Layout).
    pub owner: String,
    pub removable: bool,
}

impl Reference {
    fn describe(&self) -> String {
        let what = match self.kind {
            ReferenceKind::ForeignKey => "foreign key",
            ReferenceKind::ViewDependency => "view",
            ReferenceKind::Trigger => "trigger",
            ReferenceKind::EnumField => "Field",
            ReferenceKind::SequenceDefault => "default of Field",
            ReferenceKind::Layout => "",
        };
        format!("{what} {}", self.from).trim().to_string()
    }
}

/// Everything that refers to `id`, in a stable order: foreign keys, view
/// dependencies, triggers, enum Fields, sequence defaults, then Layouts.
pub(super) fn impact(
    project: &Project,
    reservations: &dyn IdReservations,
    id: &str,
) -> Vec<Reference> {
    let m = &project.manifest;
    let mut out = Vec::new();
    let r = |kind, from: String, owner: &str, removable| Reference {
        kind,
        from,
        owner: owner.to_string(),
        removable,
    };
    for (tid, t) in &m.tables {
        for (fk_id, fk) in &t.foreign_keys {
            if fk.references == id {
                out.push(r(
                    ReferenceKind::ForeignKey,
                    format!("{tid}.{fk_id}"),
                    tid,
                    true,
                ));
            }
        }
    }
    for (vid, v) in &m.views {
        if v.depends_on.iter().any(|d| d == id) {
            out.push(r(ReferenceKind::ViewDependency, vid.clone(), vid, true));
        }
    }
    for (tid, t) in &m.triggers {
        if t.table == id {
            out.push(r(ReferenceKind::Trigger, tid.clone(), tid, true));
        }
    }
    for (tid, t) in &m.tables {
        for (fid, f) in &t.fields {
            if f.enum_ref.as_deref() == Some(id) {
                out.push(r(
                    ReferenceKind::EnumField,
                    format!("{tid}.{fid}"),
                    tid,
                    false,
                ));
            }
        }
    }
    for (tid, t) in &m.tables {
        for (fid, f) in &t.fields {
            if f.default.as_ref().and_then(|d| d.sequence.as_deref()) == Some(id) {
                out.push(r(
                    ReferenceKind::SequenceDefault,
                    format!("{tid}.{fid}"),
                    tid,
                    true,
                ));
            }
        }
    }
    for d in reservations.references(id) {
        out.push(r(ReferenceKind::Layout, d, "", true));
    }
    out
}

fn remove_from_doc(tx: &mut Tx<'_>, r: &Reference, id: &str) -> Result<(), Diagnostic> {
    let owner = r.owner.as_str();
    let (kind, group) = locate(&tx.project().manifest, owner).ok_or_else(|| no_object(owner))?;
    let file = tx.group_file(group.as_deref())?;
    let doc = tx.doc_at(&file, &[kind.section(), owner])?;
    match r.kind {
        ReferenceKind::ForeignKey => {
            let fk = r.from.split_once('.').map_or("", |p| p.1);
            let sec = table_at_mut(doc, &["tables", owner, "foreign_keys"])
                .ok_or_else(|| unsupported(&format!("foreign keys of `{owner}`")))?;
            sec.remove(fk);
        }
        ReferenceKind::ViewDependency => {
            let t = table_at_mut(doc, &[kind.section(), owner])
                .ok_or_else(|| unsupported(&format!("view `{owner}`")))?;
            if let Some(Item::Value(v)) = t.get_mut("depends_on") {
                if let Some(a) = v.as_array_mut() {
                    a.retain(|x| x.as_str() != Some(id));
                }
            }
        }
        ReferenceKind::SequenceDefault => {
            let field = r.from.split_once('.').map_or("", |p| p.1);
            let t = table_at_mut(doc, &["tables", owner, "fields", field])
                .ok_or_else(|| unsupported(&format!("Field `{}`", r.from)))?;
            t.remove("default");
        }
        // triggers are deleted as Objects; the rest cannot be removed here
        ReferenceKind::Trigger | ReferenceKind::EnumField | ReferenceKind::Layout => {}
    }
    Ok(())
}

/// Delete Objects (and, for a Group delete, everything in it) in one step.
/// Without `remove_references`, anything outside `ids` that still refers to
/// them blocks the delete (KP0800, listing every reference). With it, the
/// inbound references are removed too: foreign keys dropped, view
/// dependencies unlisted, triggers on a deleted Table deleted, sequence
/// defaults dropped. Layout entries never block; Fields using a deleted enum
/// always do.
pub(super) fn delete_objects(
    tx: &mut Tx<'_>,
    ids: &[String],
    remove_references: bool,
) -> Result<Vec<String>, Diagnostic> {
    let mut doomed: BTreeSet<String> = BTreeSet::new();
    for id in ids {
        locate(&tx.project().manifest, id).ok_or_else(|| no_object(id))?;
        doomed.insert(id.clone());
    }
    if remove_references {
        for (tid, t) in &tx.project().manifest.triggers {
            if doomed.contains(&t.table) {
                doomed.insert(tid.clone());
            }
        }
    }
    let mut blocking = Vec::new();
    let mut to_remove = Vec::new();
    for id in &doomed {
        for r in tx.impact(id) {
            if r.kind == ReferenceKind::Layout || doomed.contains(&r.owner) {
                continue;
            }
            if remove_references && r.removable {
                to_remove.push((r, id.clone()));
            } else {
                blocking.push(format!("{} (references `{id}`)", r.describe()));
            }
        }
    }
    if !blocking.is_empty() {
        let first = ids.first().cloned().unwrap_or_default();
        return Err(diag(
            codes::DELETE_BLOCKED,
            format!("cannot delete: still referenced by {}", blocking.join("; ")),
            Some(first),
        ));
    }
    let mut changed: Vec<String> = Vec::new();
    for (r, id) in &to_remove {
        remove_from_doc(tx, r, id)?;
        if !changed.contains(&r.owner) {
            changed.push(r.owner.clone());
        }
    }
    for id in &doomed {
        let (kind, group) = locate(&tx.project().manifest, id).ok_or_else(|| no_object(id))?;
        let file = tx.group_file(group.as_deref())?;
        let section = kind.section();
        let sec = table_at_mut(tx.doc_at(&file, &[section, id])?, &[section])
            .ok_or_else(|| unsupported(&format!("Object `{id}`")))?;
        sec.remove(id);
        tx.order_remove(section, id)?;
        changed.retain(|c| c != id);
        changed.push(id.clone());
    }
    Ok(changed)
}

/// Delete an Object of any kind, with the impact list as the refusal
/// message, or (with `remove_references`) together with everything that
/// refers to it, as one undoable step. See [`Session::impact`] for the list
/// itself.
///
/// [`Session::impact`]: super::Session::impact
#[derive(Debug, Clone)]
pub struct DeleteObject {
    pub id: String,
    pub remove_references: bool,
}

impl Command for DeleteObject {
    fn apply(&self, tx: &mut Tx<'_>) -> Result<Vec<String>, Diagnostic> {
        delete_objects(tx, std::slice::from_ref(&self.id), self.remove_references)
    }
}

/// Delete many Objects as one undoable step. References between the Objects
/// being deleted do not count.
#[derive(Debug, Clone)]
pub struct BulkDeleteObjects {
    pub ids: Vec<String>,
    pub remove_references: bool,
}

impl Command for BulkDeleteObjects {
    fn apply(&self, tx: &mut Tx<'_>) -> Result<Vec<String>, Diagnostic> {
        delete_objects(tx, &self.ids, self.remove_references)
    }
}

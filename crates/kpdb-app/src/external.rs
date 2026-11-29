//! External changes (#32): what the app does when files of the open Project
//! change on disk behind its back.
//!
//! * No unsaved edits: the Project is re-read (a `reset` event), and the
//!   Objects whose definition changed are named in [`DiskChange`] so the UI
//!   can highlight and list them.
//! * Unsaved edits: nothing is loaded and nothing is overwritten. Every
//!   changed file is listed in `conflicts`; the user decides per file
//!   ([`AppCore::resolve_conflicts`]): keep mine, or take theirs.
//! * Our own saves fire watcher events too but change nothing the Session
//!   does not already know, so `files` is empty and nothing happens.
//! * A changed file that no longer parses into a model is not loaded: the
//!   last good version stays and `load_errors` says why (degraded mode);
//!   the next change, once the file is fixed, loads normally.
//!
//! Codes (KP1570-KP1589): `KP1570` changed files could not be loaded,
//! `KP1571` a file named for resolving is not waiting for a decision.
//! Recovery codes are in `recovery.rs`.

use std::collections::BTreeMap;

use kpdb_core::command::Session;
use kpdb_core::model::ObjectKind;
use kpdb_core::project::Project;
use kpdb_core::Diagnostic;

use crate::core::{dto, error};
use crate::dto::*;
use crate::dto_external::*;
use crate::watcher::WatchEvent;
use crate::AppCore;

/// Changed files could not be loaded (degraded mode).
pub const LOAD_FAILED: &str = "KP1570";
/// A file named for resolving is not waiting for a decision.
pub const NOT_A_CONFLICT: &str = "KP1571";

/// A comparable summary of every Object: its definition and its Group.
fn fingerprints(project: &Project) -> BTreeMap<String, String> {
    let m = &project.manifest;
    project
        .list(None)
        .objects
        .into_iter()
        .map(|o| {
            let def = match o.kind {
                k if k == ObjectKind::Table.as_str() => {
                    m.tables.get(&o.id).map(|v| format!("{v:?}"))
                }
                k if k == ObjectKind::View.as_str() => m.views.get(&o.id).map(|v| format!("{v:?}")),
                k if k == ObjectKind::Procedure.as_str() => {
                    m.procedures.get(&o.id).map(|v| format!("{v:?}"))
                }
                k if k == ObjectKind::Trigger.as_str() => {
                    m.triggers.get(&o.id).map(|v| format!("{v:?}"))
                }
                k if k == ObjectKind::Sequence.as_str() => {
                    m.sequences.get(&o.id).map(|v| format!("{v:?}"))
                }
                _ => m.enums.get(&o.id).map(|v| format!("{v:?}")),
            };
            (
                o.id,
                format!("{:?}|{}|{}", o.group, o.db_name, def.unwrap_or_default()),
            )
        })
        .collect()
}

/// Ids added or changed, and Ids removed, going from `before` to `after`.
fn diff(
    before: &BTreeMap<String, String>,
    after: &BTreeMap<String, String>,
) -> (Vec<String>, Vec<String>) {
    let changed = after
        .iter()
        .filter(|(id, fp)| before.get(*id) != Some(*fp))
        .map(|(id, _)| id.clone())
        .collect();
    let removed = before
        .keys()
        .filter(|id| !after.contains_key(*id))
        .cloned()
        .collect();
    (changed, removed)
}

fn nothing() -> DiskChange {
    DiskChange {
        files: Vec::new(),
        reloaded: false,
        event: None,
        changed_ids: Vec::new(),
        removed_ids: Vec::new(),
        conflicts: Vec::new(),
        unsaved: Vec::new(),
        load_errors: Vec::new(),
    }
}

fn load_failure(files: &[String], diags: &[Diagnostic]) -> Vec<DiagnosticDto> {
    let mut out = vec![DiagnosticDto {
        severity: "error".into(),
        code: LOAD_FAILED.into(),
        message: format!(
            "changed on disk but cannot be loaded, showing the last good version: {}",
            files.join(", ")
        ),
        file: None,
        line: None,
        id_path: None,
    }];
    out.extend(diags.iter().map(dto));
    out
}

/// The files waiting for a decision, and which of them hold edits of ours.
fn pending(s: &Session) -> (Vec<String>, Vec<String>) {
    if !s.is_dirty() {
        return (Vec::new(), Vec::new());
    }
    let changed = s.changed_on_disk();
    let dirty = s.dirty_files();
    let unsaved = changed
        .iter()
        .filter(|f| dirty.contains(f))
        .cloned()
        .collect();
    (changed, unsaved)
}

impl AppCore {
    /// React to files having changed on disk (see the module docs).
    pub fn handle_disk_change(&self) -> Result<DiskChange, CommandError> {
        self.with(|s| {
            let files = s.changed_on_disk();
            if files.is_empty() {
                return nothing();
            }
            if s.is_dirty() {
                let (conflicts, unsaved) = pending(s);
                return DiskChange {
                    files,
                    conflicts,
                    unsaved,
                    ..nothing()
                };
            }
            let before = fingerprints(s.project());
            if let Err(diags) = s.reload() {
                return DiskChange {
                    load_errors: load_failure(&files, &diags),
                    files,
                    ..nothing()
                };
            }
            let (changed_ids, removed_ids) = diff(&before, &fingerprints(s.project()));
            DiskChange {
                files,
                reloaded: true,
                event: Some(self.event(s, Vec::new(), true)),
                changed_ids,
                removed_ids,
                ..nothing()
            }
        })
    }

    /// Settle files that changed on disk while there were unsaved edits.
    /// Each file must be one of the pending conflicts (`KP1571` otherwise;
    /// nothing is done then). Returns what changed in the Project and what
    /// is still waiting.
    pub fn resolve_conflicts(
        &self,
        resolutions: &[FileResolution],
    ) -> Result<DiskChange, CommandError> {
        self.with(|s| {
            let (waiting, _) = pending(s);
            if let Some(r) = resolutions.iter().find(|r| !waiting.contains(&r.file)) {
                return Err(error(
                    NOT_A_CONFLICT,
                    &format!("{} is not waiting for a decision", r.file),
                ));
            }
            let pick = |c: ResolveChoice| -> Vec<String> {
                resolutions
                    .iter()
                    .filter(|r| r.choice == c)
                    .map(|r| r.file.clone())
                    .collect()
            };
            let (mine, theirs) = (pick(ResolveChoice::Mine), pick(ResolveChoice::Theirs));
            let before = fingerprints(s.project());
            if !theirs.is_empty() {
                if let Err(diags) = s.take_theirs(&theirs) {
                    return Ok(DiskChange {
                        files: theirs.clone(),
                        load_errors: load_failure(&theirs, &diags),
                        conflicts: pending(s).0,
                        ..nothing()
                    });
                }
            }
            s.keep_mine(&mine);
            let (changed_ids, removed_ids) = diff(&before, &fingerprints(s.project()));
            let (conflicts, unsaved) = pending(s);
            Ok(DiskChange {
                files: resolutions.iter().map(|r| r.file.clone()).collect(),
                reloaded: !theirs.is_empty(),
                event: Some(self.event(s, Vec::new(), true)),
                changed_ids,
                removed_ids,
                conflicts,
                unsaved,
                ..nothing()
            })
        })?
    }

    /// Check the disk now (the fallback when the watcher is degraded, and a
    /// way for the UI to ask on window focus).
    pub fn check_disk(&self) -> Result<DiskChange, CommandError> {
        self.handle_disk_change()
    }

    /// Turn one watcher event into what the UI needs to hear. An
    /// unreliable watcher marks the app degraded and still checks the disk.
    pub fn handle_watch_event(&self, ev: WatchEvent) -> WatchOutcome {
        let degraded = match ev {
            WatchEvent::Unreliable(reason) => Some(WatchDegraded { reason }),
            WatchEvent::Changed(_) => None,
        };
        let change = self
            .handle_disk_change()
            .ok()
            .filter(|c| !c.files.is_empty());
        WatchOutcome { degraded, change }
    }
}

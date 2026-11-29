//! `kpdb sync django`: two-way sync of a Project and the `models.py` files
//! of a Django project (ADR 0003, ADR 0004).
//!
//! Three sides are compared per Id and attribute: the Project, the code
//! (parsed statically, never run) and the Baseline stored in
//! `sync/django.sync.toml`. Changes only one side made are carried over to
//! the other; the same attribute changed differently on both is a conflict,
//! reported and left alone unless `--prefer` or a resolution settles it.
//!
//! Into the Project, changes go through the Plan engine (so they are one
//! undoable step). Into the code, only the schema-bearing parts of the
//! project's own `models.py` are patched, by byte-range edits on the syntax
//! tree: methods, comments, formatting and everything else stay
//! byte-identical.
//!
//! Nothing is written until the whole result is staged; then all files and
//! the Baseline are committed together or not at all. The Baseline records
//! only what both sides ended up agreeing on.
//!
//! # The per-Field override slot
//!
//! A Field can pin how Django spells it, for things the Project cannot
//! express (a custom field class, validators, extra arguments):
//!
//! ```toml
//! [tables.customer.fields.email]
//! type = "string"
//! length = 80
//! x-django = { class = "EmailField", kwargs = { validators = "[validate_email]" } }
//! ```
//!
//! `class` replaces the Field class of the generated code, and each entry
//! of `kwargs` (argument name to Python source text) is added to the call.
//! Sync never patches the class or those arguments of such a Field in the
//! code, and the Field's other arguments are patched as usual.

mod apply;
mod lens;
mod patch;
mod pyedit;

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use kpdb_core::command::Session;
use kpdb_core::merge::{Conflict, Edit, ObjectState};
use kpdb_core::plan::{Change, Plan};
use kpdb_core::sync::{merge_both, Preferences, StateBaseline};
use kpdb_core::{Diagnostic, Severity};
use serde::Serialize;

use crate::{collect_py_files, PyFile};

/// Diagnostic codes of Django sync (KP1450-KP1499).
pub mod codes {
    /// The code location or Baseline cannot be used.
    pub const BAD_SETUP: &str = "KP1450";
    /// A deletion was not carried over; `--allow-delete` does it.
    pub const DELETION_SKIPPED: &str = "KP1451";
    /// A change could not be patched into the code; reported, not applied.
    pub const NOT_PATCHED: &str = "KP1452";
    /// A new model in code gets a `kpdb:<id>` marker.
    pub const MARKER_ADDED: &str = "KP1453";
    /// A file changed on disk since the sync read it; nothing was written.
    pub const CHANGED_ON_DISK: &str = "KP1454";
    /// After applying, the sides still differ in something not explained
    /// by a conflict or a skipped deletion; the Baseline keeps the old value.
    pub const STILL_DIFFERENT: &str = "KP1455";
    /// The Baseline file is unreadable; treated as absent.
    pub const BAD_BASELINE: &str = "KP1456";
    /// The patched code does not parse; nothing was written.
    pub const PATCH_BROKE_SYNTAX: &str = "KP1457";
    /// The Project rejected the changes; nothing was written.
    pub const PROJECT_REJECTED: &str = "KP1458";
    /// A file could not be written; everything was rolled back.
    pub const WRITE_FAILED: &str = "KP1459";
}

pub(crate) fn diag(
    severity: Severity,
    code: &'static str,
    message: String,
    id: Option<&str>,
) -> Diagnostic {
    Diagnostic {
        severity,
        code,
        message,
        file: None,
        line: None,
        id_path: id.map(String::from),
    }
}

/// What to sync and how to settle it.
#[derive(Debug, Clone, Default)]
pub struct SyncOptions {
    /// The Django project folder, relative to the Project folder. Default:
    /// the `path` of the manifest's only `kind = "django"` Source.
    pub path: Option<String>,
    pub prefs: Preferences,
    /// Carry deletions over (either way). Without it they are only reported.
    pub allow_delete: bool,
}

/// One change to the code, for the review.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CodeChange {
    pub id: String,
    pub file: String,
    pub description: String,
}

/// The reviewable result of a sync; nothing has been written yet.
#[derive(Debug)]
pub struct SyncPlan {
    /// The code folder as shown (relative to the Project).
    pub code_path: String,
    /// What the Project will get, as the shared Plan engine's changes.
    pub project_changes: Vec<Change>,
    /// What the code will get.
    pub code_changes: Vec<CodeChange>,
    pub conflicts: Vec<Conflict>,
    /// The report: unmapped constructs, skipped deletions, notes.
    pub diagnostics: Vec<Diagnostic>,
    /// Applying would write a different Baseline than the stored one.
    pub baseline_changes: bool,
    pub(crate) root: PathBuf,
    pub(crate) files: Vec<PyFile>,
    pub(crate) old_baseline: StateBaseline,
    pub(crate) project_plan: Plan,
    pub(crate) allow_delete: bool,
    /// Ids with an unresolved conflict or a deletion not carried over.
    pub(crate) deferred: std::collections::BTreeSet<String>,
    /// Edits of the code, per file (parallel to `files`).
    pub(crate) edits: Vec<Vec<pyedit::TextEdit>>,
    /// Files the sync creates: path (relative to the code folder) and text.
    pub(crate) new_files: BTreeMap<String, String>,
}

impl SyncPlan {
    /// Whether the sync changes any file but the Baseline.
    pub fn is_empty(&self) -> bool {
        self.project_changes.is_empty() && self.code_changes.is_empty()
    }

    pub fn change_count(&self) -> usize {
        self.project_changes.len() + self.code_changes.len()
    }

    pub fn has_errors(&self) -> bool {
        self.diagnostics.iter().any(Diagnostic::is_error)
    }

    pub fn render(&self) -> String {
        let mut out = format!(
            "Sync plan for Django (`{}`): {} changes\n",
            self.code_path,
            self.change_count()
        );
        for c in &self.project_changes {
            out.push_str(&format!("  project: {}\n", c.describe()));
        }
        for c in &self.code_changes {
            out.push_str(&format!("  code ({}): {}\n", c.file, c.description));
        }
        for c in &self.conflicts {
            out.push_str(&format!("  conflict [{}]: {}\n", c.key, c.message));
        }
        out
    }
}

fn code_root(session: &Session, opts: &SyncOptions) -> Result<(String, PathBuf), Vec<Diagnostic>> {
    let bad = |m: String| vec![diag(Severity::Error, codes::BAD_SETUP, m, None)];
    let rel = match &opts.path {
        Some(p) => p.clone(),
        None => {
            let sources: Vec<_> = session
                .project()
                .manifest
                .sources
                .iter()
                .filter(|(_, s)| s.kind == "django")
                .collect();
            match sources.as_slice() {
                [(_, s)] if s.path.is_some() => s.path.clone().unwrap_or_default(),
                [] => {
                    return Err(bad(
                        "no code folder: pass `--path`, or add a `kind = \"django\"` Source with a `path`".into(),
                    ))
                }
                _ => {
                    return Err(bad(
                        "cannot tell which Django folder to sync: pass `--path`".into(),
                    ))
                }
            }
        }
    };
    let root = session.dir().join(&rel);
    if !root.is_dir() {
        return Err(bad(format!("`{rel}` is not a folder")));
    }
    Ok((rel, root))
}

/// Compute the sync Plan. Reads files, writes nothing.
pub fn plan_sync(session: &Session, opts: &SyncOptions) -> Result<SyncPlan, Vec<Diagnostic>> {
    let (rel, root) = code_root(session, opts)?;
    let files = collect_py_files(&root).map_err(|e| {
        vec![diag(
            Severity::Error,
            codes::BAD_SETUP,
            format!("cannot read `{rel}`: {e}"),
            None,
        )]
    })?;

    let mut diagnostics = Vec::new();
    let baseline_path = kpdb_core::sync::path_for("django");
    let stored = std::fs::read_to_string(session.dir().join(&baseline_path)).ok();
    let old_baseline = match stored.as_deref().map(StateBaseline::parse) {
        Some(Ok(b)) => b,
        Some(Err(e)) => {
            diagnostics.push(diag(
                Severity::Warning,
                codes::BAD_BASELINE,
                format!("`{baseline_path}` is unreadable ({e}); treated as a first sync"),
                None,
            ));
            StateBaseline::new("django")
        }
        None => StateBaseline::new("django"),
    };

    let project_side = lens::project_side(session.project());
    diagnostics.extend(project_side.diagnostics);
    let code = lens::code_side(&files, &old_baseline.objects, &project_side.lens);
    diagnostics.extend(code.diagnostics.iter().cloned().map(|mut d| {
        d.file = d.file.map(|f| format!("{}/{f}", rel.trim_end_matches('/')));
        d
    }));

    let ids: BTreeSet<&String> = old_baseline
        .objects
        .keys()
        .chain(project_side.lens.objects.keys())
        .chain(code.objects.keys())
        .collect();
    let mut changes: Vec<Change> = Vec::new();
    let mut conflicts: Vec<Conflict> = Vec::new();
    let mut deferred: BTreeSet<String> = BTreeSet::new();
    let project = session.project();
    let pinned = |id: &str, fid: &str| pinned_of(project, id, fid);
    let mut patcher = patch::Patcher::new(
        &files,
        &project_side.files,
        &code,
        &project_side.lens,
        &pinned,
    );
    for id in ids {
        let b = old_baseline.objects.get(id);
        let p = project_side.lens.objects.get(id).map(|o| &o.state);
        let c = code.objects.get(id).map(|o| &o.state);
        if b == p && p == c {
            continue;
        }
        let m = merge_both(id, b, p, c, &opts.prefs);
        deferred.extend(m.conflicts.iter().map(|c| c.id.clone()));
        conflicts.extend(m.conflicts);

        use kpdb_core::merge::Action;
        match m.to_code.action {
            Action::None => {
                let (edits, skipped) = split_deletions(m.to_code.edits, opts.allow_delete);
                for e in skipped {
                    deferred.insert(id.clone());
                    diagnostics.push(skipped_deletion(
                        &format!("{id}: {}", e.describe()),
                        "Project",
                        "code",
                    ));
                }
                patcher.object_edits(id, &edits);
            }
            Action::Add => patcher.add_object(id),
            Action::Remove => {
                if opts.allow_delete {
                    patcher.remove_object(id);
                } else {
                    deferred.insert(id.clone());
                    diagnostics.push(skipped_deletion(id, "Project", "code"));
                }
            }
        }
        match m.to_project.action {
            Action::Add => {
                if let Some(o) = code.objects.get(id) {
                    let mut new = o.new.clone();
                    if let Some(c) = &o.class {
                        new.group = group_for_app(project, &c.app, &mut changes);
                    }
                    changes.push(Change::AddObject(Box::new(new)));
                    patcher.mark_imported(id);
                }
            }
            Action::Remove => {
                if opts.allow_delete {
                    changes.push(Change::RemoveObject { id: id.clone() });
                } else {
                    deferred.insert(id.clone());
                    diagnostics.push(skipped_deletion(id, "code", "Project"));
                }
            }
            Action::None => {
                let (edits, skipped) = split_deletions(m.to_project.edits, opts.allow_delete);
                for e in skipped {
                    deferred.insert(id.clone());
                    diagnostics.push(skipped_deletion(
                        &format!("{id}: {}", e.describe()),
                        "code",
                        "Project",
                    ));
                }
                for e in &edits {
                    if let Edit::AddElement { element, .. } = e {
                        if let Some(fid) = element.strip_prefix("field:") {
                            patcher.mark_field(id, fid);
                        }
                    }
                }
                if !edits.is_empty() {
                    changes.push(Change::UpdateObject {
                        id: id.clone(),
                        edits,
                    });
                }
            }
        }
    }

    let patched = patcher.finish();
    diagnostics.extend(patched.diagnostics);
    let (code_changes, edits, new_files) = (patched.changes, patched.edits, patched.new_files);
    let mut plan = Plan::empty();
    plan.source = "django".into();
    plan.dialect = "postgresql".into();
    plan.changes = changes.clone();
    plan.write_baseline = false;

    let next = apply::next_baseline(&old_baseline, &project_side.lens.states(), &code.states());
    Ok(SyncPlan {
        code_path: rel,
        project_changes: changes,
        code_changes,
        edits,
        new_files,
        conflicts,
        diagnostics,
        baseline_changes: stored.is_none() || next != old_baseline,
        root,
        files,
        old_baseline,
        project_plan: plan,
        allow_delete: opts.allow_delete,
        deferred,
    })
}

fn skipped_deletion(what: &str, gone_in: &str, kept_in: &str) -> Diagnostic {
    diag(
        Severity::Warning,
        codes::DELETION_SKIPPED,
        format!("{what} was deleted in the {gone_in} but is kept in the {kept_in}; `--allow-delete` carries deletions over"),
        None,
    )
}

/// Split off the edits that delete (elements), which need `--allow-delete`.
fn split_deletions(edits: Vec<Edit>, allow: bool) -> (Vec<Edit>, Vec<Edit>) {
    if allow {
        return (edits, Vec::new());
    }
    edits
        .into_iter()
        .partition(|e| !matches!(e, Edit::RemoveElement { .. }))
}

pub(crate) type States = BTreeMap<String, ObjectState>;

/// What the Project pins for Field `fid` of Object `id` in the code: the
/// `x-django` slot.
fn pinned_of(project: &kpdb_core::Project, id: &str, fid: &str) -> patch::Pinned {
    use kpdb_core::model::Raw;
    let mut out = patch::Pinned::default();
    let Some(Raw::Table(slot)) = project
        .manifest
        .tables
        .get(id)
        .and_then(|t| t.fields.get(fid))
        .and_then(|f| f.extra.get("x-django"))
    else {
        return out;
    };
    out.class = slot.contains_key("class");
    if let Some(Raw::Table(kw)) = slot.get("kwargs") {
        out.kwargs = kw.keys().cloned().collect();
    }
    out
}

/// The Group an app of the code maps to: the Group `[targets.django.apps]`
/// maps to it, the root for the default app, else a Group of its own
/// (added to `changes` when it does not exist).
fn group_for_app(
    project: &kpdb_core::Project,
    app: &str,
    changes: &mut Vec<Change>,
) -> Option<String> {
    let cfg = project.manifest.targets.django.as_ref();
    if let Some((g, _)) = cfg.and_then(|c| c.apps.iter().find(|(_, a)| a.as_str() == app)) {
        return Some(g.clone());
    }
    let default = cfg.and_then(|c| c.default_app.as_deref()).unwrap_or("core");
    if app == default {
        return None;
    }
    let id = kpdb_core::command::slugify(app);
    let exists = changes
        .iter()
        .any(|c| matches!(c, Change::AddGroup { id: g, .. } if *g == id))
        || project.manifest.groups.contains_key(&id);
    if !exists {
        changes.push(Change::AddGroup {
            id: id.clone(),
            parent: None,
            display_name: Some(app.to_string()),
        });
    }
    Some(id)
}

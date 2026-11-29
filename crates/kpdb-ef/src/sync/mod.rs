//! `kpdb sync ef`: two-way sync of a Project and the EF Core code of a
//! .NET project (ADR 0003, ADR 0004).
//!
//! Three sides are compared per Id and attribute: the Project, the code
//! (parsed statically, never run) and the Baseline stored in
//! `sync/ef.sync.toml`. Changes only one side made are carried over to the
//! other; the same attribute changed differently on both is a conflict,
//! reported and left alone unless `--prefer` or a resolution settles it.
//!
//! # Ownership
//!
//! Entities, configuration, enums and the `DbContext` are generated into
//! `*.g.cs` files, *fully owned* by kpdb (the export header says so). Hand
//! written members live in separate partial files and in the
//! `ConfigureExtra` / `OnModelCreatingPartial` hooks, and sync never opens
//! them for writing. Sync only ever writes `*.g.cs` files (and the Project
//! and the Baseline).
//!
//! # Edits inside an owned file
//!
//! A change made inside a `*.g.cs` file is not lost and not special: the
//! code is read by the importer, so it is an ordinary change of the code
//! side and merges into the Project like any other. Afterwards the owned
//! files are *regenerated* from the merged Project, which writes them in the
//! export's canonical form. That means, inside an owned file:
//!
//! * what the Project can express (properties, keys, indexes, foreign keys,
//!   `OnDelete`, comments, defaults) is merged and survives;
//! * formatting, comments and anything else the export does not produce are
//!   replaced whenever sync has changes for the code (a sync with no change
//!   for the code leaves the files alone);
//! * a file holding a construct the import cannot map (see the report) is
//!   never rewritten, nor deleted, and nothing of it is imported;
//! * a file of an Object with an unresolved conflict or a deletion that
//!   was not carried over (`--allow-delete`) is left as it is.
//!
//! Entities declared by hand outside `*.g.cs` files are imported into the
//! Project when new, but no `*.g.cs` is generated for them (it would
//! declare the class twice) and changes of the Project are not carried to
//! them: both are reported.
//!
//! Into the Project, changes go through the Plan engine (one undoable step).
//! Nothing is written until the whole result is staged; then all files and
//! the Baseline are committed together or not at all. The Baseline records
//! only what both sides ended up agreeing on.
//!
//! # Round-trip gaps
//!
//! The importer does not give back everything the export writes (unique
//! constraints read as unique indexes, enum value db strings are not read,
//! a foreign key without `OnDelete` reads with EF's convention, namespaces
//! are ignored). Both sides are read through the same importer, so these
//! never show up as differences; see `lens`. Consequently: a Table that is
//! new in the code lands in the Project root whatever its namespace, and
//! edits of enum db strings in code are not merged.

mod apply;
mod lens;

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use kpdb_core::command::Session;
use kpdb_core::merge::{Conflict, Edit, ObjectState};
use kpdb_core::plan::{Change, Plan};
use kpdb_core::sync::{merge_both, Preferences, StateBaseline};
use kpdb_core::{Diagnostic, Severity};
use serde::Serialize;

use crate::CsFile;
use apply::OWNED_HEADER;

/// Diagnostic codes of EF sync (KP1460-KP1499).
pub mod codes {
    /// The code location or Baseline cannot be used.
    pub const BAD_SETUP: &str = "KP1460";
    /// A deletion was not carried over; `--allow-delete` does it.
    pub const DELETION_SKIPPED: &str = "KP1461";
    /// A change cannot be carried to code that is not generated.
    pub const NOT_GENERATED: &str = "KP1462";
    /// A new entity written by hand is imported but gets no `.g.cs`.
    pub const HAND_WRITTEN_IMPORTED: &str = "KP1463";
    /// A file changed on disk since the sync read it; nothing was written.
    pub const CHANGED_ON_DISK: &str = "KP1464";
    /// After applying, the sides still differ in something not explained
    /// by a conflict or a skipped deletion; the Baseline keeps the old value.
    pub const STILL_DIFFERENT: &str = "KP1465";
    /// The Baseline file is unreadable; treated as absent.
    pub const BAD_BASELINE: &str = "KP1466";
    /// An Object uses a construct the import cannot map; it is left alone.
    pub const UNMAPPED_KEPT: &str = "KP1467";
    /// A generated file holds unmapped constructs; it is not rewritten.
    pub const FILE_LEFT_ALONE: &str = "KP1468";
    /// The Project rejected the changes; nothing was written.
    pub const PROJECT_REJECTED: &str = "KP1469";
    /// A file could not be written; everything was rolled back.
    pub const WRITE_FAILED: &str = "KP1470";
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
    /// The EF project folder, relative to the Project folder. Default: the
    /// `path` of the manifest's only `kind = "ef"` Source.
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
    pub(crate) files: Vec<CsFile>,
    pub(crate) old_baseline: StateBaseline,
    pub(crate) project_plan: Plan,
    /// Ids with an unresolved conflict, a deletion not carried over, or
    /// code sync cannot write; their files are never touched.
    pub(crate) deferred: BTreeSet<String>,
    /// Ids whose generated files are never written or deleted: unmapped,
    /// declared by hand, or wholly kept (an Object deleted on one side or
    /// edited and deleted).
    pub(crate) blocked: BTreeSet<String>,
    /// What the Project must look like for the files to keep what the code
    /// has for deferred attributes and elements.
    pub(crate) shadow: Plan,
    /// Ids of Objects the code has but the import cannot map: they keep
    /// their old Baseline entry.
    pub(crate) unmapped_ids: BTreeSet<String>,
    /// Owned files holding unmapped constructs: never rewritten.
    pub(crate) left_alone: BTreeSet<String>,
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
            "Sync plan for EF (`{}`): {} changes\n",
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
                .filter(|(_, s)| s.kind == crate::KIND)
                .collect();
            match sources.as_slice() {
                [(_, s)] if s.path.is_some() => s.path.clone().unwrap_or_default(),
                [] => return Err(bad(
                    "no code folder: pass `--path`, or add a `kind = \"ef\"` Source with a `path`"
                        .into(),
                )),
                _ => {
                    return Err(bad(
                        "cannot tell which EF folder to sync: pass `--path`".into()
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

/// The `.cs` files below `root`, paths relative to it (`/` separated).
fn collect_cs_files(root: &Path) -> std::io::Result<Vec<CsFile>> {
    let mut out = Vec::new();
    for p in crate::source::cs_files(root)? {
        let text = std::fs::read_to_string(&p)?;
        let path = p
            .strip_prefix(root)
            .unwrap_or(&p)
            .to_string_lossy()
            .replace('\\', "/");
        out.push(CsFile { path, text });
    }
    Ok(out)
}

pub(crate) fn is_owned_path(path: &str) -> bool {
    path.ends_with(".g.cs")
}

/// The Id a generated file belongs to: its first unindented `// kpdb:<id>`
/// marker. The `DbContext` has none.
pub(crate) fn owner_of(text: &str) -> Option<String> {
    text.lines().find_map(|l| {
        let id = l.strip_prefix("// kpdb:")?.trim();
        (!id.is_empty() && !id.contains('.')).then(|| id.to_string())
    })
}

/// Compute the sync Plan. Reads files, writes nothing.
pub fn plan_sync(session: &Session, opts: &SyncOptions) -> Result<SyncPlan, Vec<Diagnostic>> {
    let (rel, root) = code_root(session, opts)?;
    let files = collect_cs_files(&root).map_err(|e| {
        vec![diag(
            Severity::Error,
            codes::BAD_SETUP,
            format!("cannot read `{rel}`: {e}"),
            None,
        )]
    })?;

    let mut diagnostics = Vec::new();
    let baseline_path = kpdb_core::sync::path_for("ef");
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
            StateBaseline::new("ef")
        }
        None => StateBaseline::new("ef"),
    };

    let project = session.project();
    let export = kpdb_core::export::ef::generate(project);
    diagnostics.extend(export.report.iter().cloned());
    let project_side = lens::project_side(project, &export.files);
    let code = lens::code_side(&files, &old_baseline.objects, &project_side.lens, project);
    diagnostics.extend(code.lens.diagnostics.iter().cloned().map(|mut d| {
        d.file = d.file.map(|f| format!("{}/{f}", rel.trim_end_matches('/')));
        d
    }));

    // Entities declared outside the owned files: present in the whole
    // code but not in what the owned files alone describe.
    let owned: Vec<CsFile> = files
        .iter()
        .filter(|f| is_owned_path(&f.path))
        .cloned()
        .collect();
    let owned_names: BTreeSet<String> = crate::read_marked(&owned)
        .read
        .model
        .objects
        .iter()
        .map(|o| o.name.name.clone())
        .collect();
    let hand_ids: BTreeSet<String> = code
        .lens
        .objects
        .iter()
        .filter(|(_, o)| !owned_names.contains(&o.new.db_name))
        .map(|(id, _)| id.clone())
        .collect();
    let unmapped_names: BTreeSet<&String> = code.unmapped.iter().map(|q| &q.name).collect();
    let unmapped_ids: BTreeSet<String> = old_baseline
        .objects
        .iter()
        .map(|(id, s)| (id, s))
        .chain(
            project_side
                .lens
                .objects
                .iter()
                .map(|(id, o)| (id, &o.state)),
        )
        .filter(|(_, s)| {
            s.elements
                .get("")
                .and_then(|a| a.get("db_name"))
                .is_some_and(
                    |v| matches!(v, kpdb_core::merge::Val::Str(n) if unmapped_names.contains(n)),
                )
        })
        .map(|(id, _)| id.clone())
        .collect();
    let left_alone: BTreeSet<String> = code
        .lens
        .diagnostics
        .iter()
        .filter(|d| {
            matches!(
                d.code,
                crate::codes::INHERITANCE
                    | crate::codes::OWNED
                    | crate::codes::TABLE_SPLITTING
                    | crate::codes::UNMAPPED_TYPE
                    | crate::codes::SHADOW_KEY
            )
        })
        .filter_map(|d| d.file.clone())
        .map(|f| {
            f.strip_prefix(&format!("{}/", rel.trim_end_matches('/')))
                .unwrap_or(&f)
                .to_string()
        })
        .filter(|f| is_owned_path(f))
        .collect();
    for f in &left_alone {
        diagnostics.push(diag(
            Severity::Warning,
            codes::FILE_LEFT_ALONE,
            format!("`{f}` holds constructs sync cannot map; it is never rewritten or deleted"),
            None,
        ));
    }

    let ids: BTreeSet<&String> = old_baseline
        .objects
        .keys()
        .chain(project_side.lens.objects.keys())
        .chain(code.lens.objects.keys())
        .collect();
    let mut changes: Vec<Change> = Vec::new();
    let mut code_changes: Vec<CodeChange> = Vec::new();
    let mut conflicts: Vec<Conflict> = Vec::new();
    let mut deferred: BTreeSet<String> = BTreeSet::new();
    // Objects whose files are never written, and the Project edits that
    // make the generated files keep what the code has for what is deferred.
    let mut blocked: BTreeSet<String> = BTreeSet::new();
    let mut shadow: Vec<Change> = Vec::new();
    let file_of = |id: &str| -> String {
        let marker = format!("// kpdb:{id}\n");
        export
            .files
            .iter()
            .map(|f| (&f.path, &f.content))
            .chain(files.iter().map(|f| (&f.path, &f.text)))
            .find(|(p, t)| !p.ends_with("Configuration.g.cs") && t.contains(&marker))
            .map(|(p, _)| p.clone())
            .unwrap_or_else(|| format!("{}.g.cs", kpdb_core::export::ef::pascal(id)))
    };
    for id in ids {
        if unmapped_ids.contains(id) {
            deferred.insert(id.clone());
            blocked.insert(id.clone());
            diagnostics.push(diag(
                Severity::Warning,
                codes::UNMAPPED_KEPT,
                format!("`{id}` uses a construct the import cannot map in the code; it is left as it is"),
                Some(id),
            ));
            continue;
        }
        let b = old_baseline.objects.get(id);
        let p = project_side.lens.objects.get(id).map(|o| &o.state);
        let c = code.lens.objects.get(id).map(|o| &o.state);
        if b == p && p == c {
            continue;
        }
        let m = merge_both(id, b, p, c, &opts.prefs);
        let code_state = c;
        for k in &m.conflicts {
            deferred.insert(k.id.clone());
            if k.element.is_empty() && k.attr.is_none() {
                blocked.insert(k.id.clone());
                continue;
            }
            let edit = match (&k.attr, code_state.and_then(|s| s.elements.get(&k.element))) {
                (Some(a), attrs) => Edit::Set {
                    element: k.element.clone(),
                    attr: a.clone(),
                    from: None,
                    to: attrs.and_then(|e| e.get(a)).cloned(),
                },
                (None, Some(attrs)) => Edit::AddElement {
                    element: k.element.clone(),
                    attrs: attrs.clone(),
                },
                (None, None) => Edit::RemoveElement {
                    element: k.element.clone(),
                },
            };
            shadow.push(Change::UpdateObject {
                id: k.id.clone(),
                edits: vec![edit],
            });
        }
        conflicts.extend(m.conflicts);
        let hand = hand_ids.contains(id);

        use kpdb_core::merge::Action;
        let mut to_code: Vec<String> = Vec::new();
        match m.to_code.action {
            Action::None => {
                let (edits, skipped) = split_deletions(m.to_code.edits, opts.allow_delete);
                for e in skipped {
                    deferred.insert(id.clone());
                    if let Edit::RemoveElement { element } = &e {
                        if let Some(attrs) = code_state.and_then(|s| s.elements.get(element)) {
                            shadow.push(Change::UpdateObject {
                                id: id.clone(),
                                edits: vec![Edit::AddElement {
                                    element: element.clone(),
                                    attrs: attrs.clone(),
                                }],
                            });
                        }
                    }
                    diagnostics.push(skipped_deletion(
                        &format!("{id}: {}", e.describe()),
                        "Project",
                        "code",
                    ));
                }
                to_code.extend(edits.iter().map(Edit::describe));
            }
            Action::Add => to_code.push("add".into()),
            Action::Remove => {
                if opts.allow_delete {
                    to_code.push("remove".into());
                } else {
                    deferred.insert(id.clone());
                    blocked.insert(id.clone());
                    diagnostics.push(skipped_deletion(id, "Project", "code"));
                }
            }
        }
        if hand && !to_code.is_empty() {
            deferred.insert(id.clone());
            blocked.insert(id.clone());
            diagnostics.push(diag(
                Severity::Warning,
                codes::NOT_GENERATED,
                format!("`{id}` is declared by hand, not in a generated file; the Project's changes ({}) are not carried to it", to_code.join("; ")),
                Some(id),
            ));
            to_code.clear();
        }
        let file = file_of(id);
        code_changes.extend(to_code.into_iter().map(|description| CodeChange {
            id: id.clone(),
            file: file.clone(),
            description,
        }));

        match m.to_project.action {
            Action::Add => {
                if let Some(o) = code.lens.objects.get(id) {
                    changes.push(Change::AddObject(Box::new(o.new.clone())));
                    if hand {
                        diagnostics.push(diag(
                            Severity::Warning,
                            codes::HAND_WRITTEN_IMPORTED,
                            format!("`{id}` is declared by hand; it is imported, but no generated file is written for it"),
                            Some(id),
                        ));
                    }
                }
            }
            Action::Remove => {
                if opts.allow_delete {
                    changes.push(Change::RemoveObject { id: id.clone() });
                } else {
                    deferred.insert(id.clone());
                    blocked.insert(id.clone());
                    diagnostics.push(skipped_deletion(id, "code", "Project"));
                }
            }
            Action::None => {
                let (edits, skipped) = split_deletions(m.to_project.edits, opts.allow_delete);
                for e in skipped {
                    deferred.insert(id.clone());
                    if let Edit::RemoveElement { element } = &e {
                        shadow.push(Change::UpdateObject {
                            id: id.clone(),
                            edits: vec![Edit::RemoveElement {
                                element: element.clone(),
                            }],
                        });
                    }
                    diagnostics.push(skipped_deletion(
                        &format!("{id}: {}", e.describe()),
                        "code",
                        "Project",
                    ));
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

    // Owned files the Project's layout puts elsewhere (an Object moved to
    // another Group changes its folder and namespace, which are no part of
    // what is compared) or that are missing or stale.
    blocked.extend(hand_ids.iter().cloned());
    let skip = |text: &str, path: &str| {
        left_alone.contains(path)
            || owner_of(text).is_some_and(|o| blocked.contains(&o) || unmapped_ids.contains(&o))
    };
    let on_disk: BTreeSet<&str> = files.iter().map(|f| f.path.as_str()).collect();
    let exported: BTreeSet<&str> = export.files.iter().map(|g| g.path.as_str()).collect();
    let mut layout: Vec<CodeChange> = Vec::new();
    for g in export
        .files
        .iter()
        .filter(|g| !on_disk.contains(g.path.as_str()))
    {
        if skip(&g.content, &g.path) {
            continue;
        }
        layout.push(CodeChange {
            id: owner_of(&g.content).unwrap_or_default(),
            file: g.path.clone(),
            description: "write file".into(),
        });
    }
    for f in files
        .iter()
        .filter(|f| is_owned_path(&f.path) && f.text.starts_with(OWNED_HEADER))
        .filter(|f| !exported.contains(f.path.as_str()) && !skip(&f.text, &f.path))
    {
        layout.push(CodeChange {
            id: owner_of(&f.text).unwrap_or_default(),
            file: f.path.clone(),
            description: "remove file".into(),
        });
    }
    // a stale file of an Object the Project deleted is the deletion itself
    layout.retain(|l| {
        l.id.is_empty()
            || !code_changes
                .iter()
                .any(|c| c.id == l.id && c.description == "add")
    });
    code_changes.extend(layout);

    let mut plan = Plan::empty();
    plan.source = crate::KIND.into();
    plan.dialect = lens::dialect_of(project);
    plan.changes = changes.clone();
    plan.write_baseline = false;

    let mut shadow_plan = Plan::empty();
    shadow_plan.source = crate::KIND.into();
    shadow_plan.dialect = lens::dialect_of(project);
    shadow_plan.changes = shadow;
    shadow_plan.write_baseline = false;

    let mut next = apply::next_baseline(
        &old_baseline,
        &project_side.lens.states(),
        &code.lens.states(),
    );
    keep_unmapped(&mut next, &old_baseline, &unmapped_ids);
    Ok(SyncPlan {
        code_path: rel,
        project_changes: changes,
        code_changes,
        conflicts,
        diagnostics,
        baseline_changes: stored.is_none() || next != old_baseline,
        root,
        files,
        old_baseline,
        project_plan: plan,
        deferred,
        blocked,
        shadow: shadow_plan,
        unmapped_ids,
        left_alone,
    })
}

/// Unmapped Objects keep whatever the Baseline had.
pub(crate) fn keep_unmapped(
    next: &mut StateBaseline,
    old: &StateBaseline,
    unmapped: &BTreeSet<String>,
) {
    for id in unmapped {
        match old.objects.get(id) {
            Some(s) => {
                next.objects.insert(id.clone(), s.clone());
            }
            None => {
                next.objects.remove(id);
            }
        }
    }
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

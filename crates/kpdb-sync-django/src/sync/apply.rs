//! Applying a sync: stage everything in memory, check it, then commit all
//! files and the Baseline together.

use std::collections::BTreeSet;
use std::path::PathBuf;

use kpdb_core::command::Session;
use kpdb_core::sync::commit::{commit, CommitError, Write};
use kpdb_core::sync::{settle, StateBaseline};
use kpdb_core::{Diagnostic, Severity};

use super::{codes, diag, lens, pyedit, States, SyncPlan};

/// The Baseline after a sync that left the sides in these states.
pub(super) fn next_baseline(old: &StateBaseline, project: &States, code: &States) -> StateBaseline {
    let ids: BTreeSet<&String> = old
        .objects
        .keys()
        .chain(project.keys())
        .chain(code.keys())
        .collect();
    let mut next = StateBaseline::new("django");
    for id in ids {
        if let Some(st) = settle(old.objects.get(id), project.get(id), code.get(id)) {
            next.objects.insert(id.clone(), st);
        }
    }
    next
}

/// What an applied sync wrote.
#[derive(Debug)]
pub struct SyncApplied {
    /// Paths written, relative to the Project folder, `/` separated.
    pub written: Vec<String>,
    pub diagnostics: Vec<Diagnostic>,
}

impl SyncPlan {
    /// Apply the sync: the Project's changes in `session` (in memory), the
    /// patched code and the new Baseline, all committed together. On any
    /// failure no file and no Baseline has changed.
    pub fn apply(&self, session: &mut Session) -> Result<SyncApplied, Vec<Diagnostic>> {
        let fail = |code, m: String| vec![diag(Severity::Error, code, m, None)];
        let mut diagnostics = Vec::new();

        if !self.project_plan.changes.is_empty() {
            self.project_plan.apply(session).map_err(|r| {
                let mut d = r.diagnostics;
                d.push(diag(
                    Severity::Error,
                    codes::PROJECT_REJECTED,
                    "the Project rejected the changes; nothing was written".into(),
                    None,
                ));
                d
            })?;
        }

        // The code after patching.
        let mut patched = self.files.clone();
        for (f, edits) in patched.iter_mut().zip(&self.edits) {
            if edits.is_empty() {
                continue;
            }
            let text = pyedit::apply(&f.text, edits).ok_or_else(|| {
                fail(
                    codes::PATCH_BROKE_SYNTAX,
                    format!("two edits of `{}` overlap; nothing was written", f.path),
                )
            })?;
            if pyedit::parses(&f.text) && !pyedit::parses(&text) {
                return Err(fail(
                    codes::PATCH_BROKE_SYNTAX,
                    format!(
                        "the patched `{}` would not parse; nothing was written",
                        f.path
                    ),
                ));
            }
            f.text = text;
        }

        for (path, text) in &self.new_files {
            patched.push(crate::PyFile {
                path: path.clone(),
                text: text.clone(),
            });
        }

        // Both sides after the sync, and what they agree on.
        let project_side = lens::project_side(session.project());
        let code_after = lens::code_side(&patched, &self.old_baseline.objects, &project_side.lens);
        let next = next_baseline(
            &self.old_baseline,
            &project_side.lens.states(),
            &code_after.states(),
        );

        // Differences nothing explains (a change sync cannot patch in).
        let (ps, cs) = (project_side.lens.states(), code_after.states());
        for id in ps.keys().chain(cs.keys()).collect::<BTreeSet<_>>() {
            if ps.get(id) != cs.get(id) && !self.deferred.contains(id) {
                diagnostics.push(diag(
                    Severity::Warning,
                    codes::STILL_DIFFERENT,
                    format!("`{id}` still differs between the Project and the code after the sync; the Baseline keeps its old value for what differs"),
                    Some(id),
                ));
            }
        }

        let mut patched_paths = patched.iter().map(|f| f.path.as_str());
        if let Some(bad) = patched_paths.find(|p| !kpdb_core::names::is_contained(p)) {
            return Err(fail(
                codes::WRITE_FAILED,
                format!("refusing to write `{bad}`: it is outside the Source path"),
            ));
        }
        let mut writes: Vec<Write> = Vec::new();
        for now in &patched[self.files.len()..] {
            writes.push(Write {
                path: self.root.join(&now.path),
                content: Some(now.text.clone()),
                expected: None,
            });
        }
        for (orig, now) in self.files.iter().zip(&patched) {
            // lines inserted into the code are LF; the file keeps its own line endings
            let text = kpdb_core::eol::encode(&now.text, kpdb_core::eol::detect(&orig.text));
            if kpdb_core::eol::normalize(&orig.text) != kpdb_core::eol::normalize(&text) {
                writes.push(Write {
                    path: self.root.join(&orig.path),
                    content: Some(text),
                    expected: Some(orig.text.clone()),
                });
            }
        }
        let dir = session.dir().to_path_buf();
        for path in session.files() {
            // the file as it is written to disk (its own line-ending style), so a CRLF
            // Project file that did not change is not rewritten
            let now = session.file_text_for_disk(&path);
            let disk = std::fs::read_to_string(dir.join(&path)).ok();
            // a file whose lines are the same is left as it is, whatever its endings
            let same = match (&now, &disk) {
                (Some(a), Some(b)) => kpdb_core::eol::normalize(a) == kpdb_core::eol::normalize(b),
                (None, None) => true,
                _ => false,
            };
            if !same {
                writes.push(Write {
                    path: dir.join(&path),
                    content: now,
                    expected: disk,
                });
            }
        }
        let baseline_path = kpdb_core::sync::path_for("django");
        let disk = std::fs::read_to_string(dir.join(&baseline_path)).ok();
        // written in the style of the existing Baseline, else of the Project's manifest
        let style = disk
            .as_deref()
            .map(kpdb_core::eol::detect)
            .unwrap_or_else(|| session.eol_of(&baseline_path));
        let text = kpdb_core::eol::encode(&next.to_toml(), style);
        let same = disk
            .as_deref()
            .is_some_and(|d| kpdb_core::eol::normalize(d) == kpdb_core::eol::normalize(&text));
        if !same {
            writes.push(Write {
                path: dir.join(&baseline_path),
                content: Some(text),
                expected: disk,
            });
        }

        let written = commit(&writes).map_err(|e| match e {
            CommitError::ChangedOnDisk(_) => fail(codes::CHANGED_ON_DISK, e.to_string()),
            CommitError::Io { .. } => fail(codes::WRITE_FAILED, e.to_string()),
        })?;
        let written = written
            .iter()
            .map(|p| {
                p.strip_prefix(&dir)
                    .map(PathBuf::from)
                    .unwrap_or_else(|_| p.clone())
                    .to_string_lossy()
                    .replace('\\', "/")
            })
            .collect();
        diagnostics.shrink_to_fit();
        Ok(SyncApplied {
            written,
            diagnostics,
        })
    }
}

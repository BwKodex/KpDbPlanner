//! Session API for external changes and recovery (#32): which files hold
//! unsaved edits, resolving a file that changed on disk (take theirs or
//! keep ours), and snapshotting and restoring unsaved work.
//!
//! Resolving is per file, so a Session with unsaved edits can still follow
//! an external change to a file it did not touch. Undo and redo are cleared
//! by every operation here that changes the working copy (the stacks refer
//! to text that no longer exists).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::{chunk_all, open_texts, Session};
use crate::diagnostic::Diagnostic;
use crate::layout::LayoutIndex;

/// One file with unsaved edits, as kept in a recovery snapshot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnsavedFile {
    pub path: String,
    /// The working text; `None` when the edits deleted the file.
    pub text: Option<String>,
    /// What the file held on disk when the edits started (`None`: it did
    /// not exist). Restoring skips the file when the disk has moved on.
    pub base: Option<String>,
}

/// What [`Session::restore_unsaved`] did.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Restored {
    /// Files whose unsaved edits are back in the working copy.
    pub restored: Vec<String>,
    /// Files left as they are on disk because they changed there after the
    /// snapshot was taken.
    pub skipped: Vec<String>,
}

impl Session {
    /// Files whose working text differs from disk (as we last saw it): the
    /// files a save would write. Sorted.
    pub fn dirty_files(&self) -> Vec<String> {
        self.dirty_paths()
    }

    /// The unsaved edits, for a recovery snapshot.
    pub fn unsaved(&self) -> Vec<UnsavedFile> {
        self.dirty_paths()
            .into_iter()
            .map(|path| UnsavedFile {
                text: self.texts.get(&path).cloned(),
                base: self.disk.get(&path).cloned(),
                path,
            })
            .collect()
    }

    /// Replace the working copy and the model, as after opening `texts`.
    /// On failure (the manifest does not parse into a model) nothing changes.
    fn reinstall(
        &mut self,
        texts: BTreeMap<String, String>,
        disk: BTreeMap<String, String>,
    ) -> Result<(), Vec<Diagnostic>> {
        if !texts.contains_key(&self.manifest_file) {
            return Err(vec![super::diag(
                super::codes::IO,
                format!("{} is missing", self.manifest_file),
                None,
            )]);
        }
        let (opened, tagged) = open_texts(&texts, &self.manifest_file);
        let Some(project) = opened.project else {
            return Err(opened.diagnostics);
        };
        self.split = texts.keys().any(|k| k.ends_with(super::GROUP_FILE));
        self.disk = disk;
        self.chunking = chunk_all(&texts, self.chunk_bytes);
        self.layout_index = LayoutIndex::build(&texts);
        self.install(project, tagged, opened.diagnostics, &texts);
        self.texts = texts;
        self.undo.clear();
        self.redo.clear();
        self.open_key = None;
        Ok(())
    }

    /// Load the disk version of `paths` (a file deleted on disk is dropped),
    /// discarding our edits to them. Other files and their edits stay. On
    /// failure (the disk version does not parse into a model) nothing changes.
    pub fn take_theirs(&mut self, paths: &[String]) -> Result<(), Vec<Diagnostic>> {
        let mut texts = self.texts.clone();
        let mut disk = self.disk.clone();
        for p in paths {
            match self.disk_content(p) {
                Some(t) => {
                    texts.insert(p.clone(), t.clone());
                    disk.insert(p.clone(), t);
                }
                None => {
                    texts.remove(p);
                    disk.remove(p);
                }
            }
        }
        self.reinstall(texts, disk)?;
        // the disk version's own line-ending style comes with it
        for p in paths {
            match std::fs::read_to_string(self.dir().join(p)) {
                Ok(raw) => {
                    self.eols.insert(p.clone(), crate::eol::detect(&raw));
                }
                Err(_) => {
                    self.eols.remove(p);
                }
            }
        }
        Ok(())
    }

    /// Keep our version of `paths` although they changed on disk: from now
    /// on the disk version counts as seen, so the next save overwrites it
    /// without a conflict. Call this only after the user chose it.
    pub fn keep_mine(&mut self, paths: &[String]) {
        for p in paths {
            match self.disk_content(p) {
                Some(t) => self.disk.insert(p.clone(), t),
                None => self.disk.remove(p),
            };
        }
    }

    /// Put unsaved edits from a snapshot back into the working copy. A file
    /// whose disk version changed since the snapshot is skipped (listed in
    /// [`Restored::skipped`]), so restoring can never hide an external edit.
    pub fn restore_unsaved(&mut self, files: &[UnsavedFile]) -> Result<Restored, Vec<Diagnostic>> {
        let mut out = Restored::default();
        let mut texts = self.texts.clone();
        for f in files {
            if self.disk_content(&f.path) != f.base {
                out.skipped.push(f.path.clone());
                continue;
            }
            match &f.text {
                Some(t) => texts.insert(f.path.clone(), t.clone()),
                None => texts.remove(&f.path),
            };
            out.restored.push(f.path.clone());
        }
        let disk = self.disk.clone();
        self.reinstall(texts, disk)?;
        Ok(out)
    }
}

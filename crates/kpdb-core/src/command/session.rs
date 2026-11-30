//! The editing session: working copies of the Project's files, the undo and
//! redo stacks, and the command transaction.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use indexmap::IndexMap;
use toml_edit::{DocumentMut, Item};

use super::chunks::{ChunkMeta, Chunking, FileChunks, CHUNK_BYTES};
use super::edit::diag;
use super::{codes, slugify, Command};
use crate::diagnostic::{Diagnostic, Severity};
use crate::index::Index;
use crate::model::{Group, ObjectKind};
use crate::project::{self, Project, MANIFEST_FILE};
use crate::split::{FileSource, GROUP_FILE};
use crate::validate::Owner;

mod external;
mod incremental;

pub use external::{Restored, UnsavedFile};

/// The new content of one file; `None` means the file does not exist.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FilePatch {
    /// Path relative to the Project folder, `/` separated.
    pub path: String,
    /// `None`: the whole file; `Some(n)`: only chunk `n` of a large file
    /// (`before` and `after` are then that chunk's text), so undo history
    /// of a big Project does not hold a copy of the whole file per step.
    pub chunk: Option<usize>,
    pub before: Option<String>,
    pub after: Option<String>,
    /// For a whole-file patch: how the file was cut into chunks before and
    /// after, so that per-chunk patches recorded around it stay valid.
    pub lens_before: Option<Vec<usize>>,
    pub lens_after: Option<Vec<usize>>,
}

/// A change to a set of files and, by swapping, its inverse.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Patch {
    pub files: Vec<FilePatch>,
}

impl Patch {
    pub fn inverse(&self) -> Patch {
        Patch {
            files: self
                .files
                .iter()
                .map(|f| FilePatch {
                    path: f.path.clone(),
                    chunk: f.chunk,
                    before: f.after.clone(),
                    after: f.before.clone(),
                    lens_before: f.lens_after.clone(),
                    lens_after: f.lens_before.clone(),
                })
                .collect(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }
}

/// What a successful command did.
#[derive(Debug)]
pub struct Applied {
    /// Ids of the Objects (or Groups) whose content changed.
    pub changed_ids: Vec<String>,
    /// Files that changed, relative to the Project folder.
    pub files: Vec<String>,
    /// Warnings the edit introduced (never blocking).
    pub warnings: Vec<Diagnostic>,
}

/// A command that was refused; the Project is unchanged.
#[derive(Debug)]
pub struct Rejected {
    pub diagnostics: Vec<Diagnostic>,
}

/// Where Baselines and Layouts still refer to an Id. Layouts (#26) and
/// Baselines (#39) implement this; until then [`NoReservations`] is used.
pub trait IdReservations {
    /// Human-readable descriptions of what still refers to `id`, e.g.
    /// `Layout "billing"`. Empty when nothing does.
    fn references(&self, id: &str) -> Vec<String>;
}

/// No Baselines or Layouts exist yet.
pub struct NoReservations;

impl IdReservations for NoReservations {
    fn references(&self, _id: &str) -> Vec<String> {
        Vec::new()
    }
}

struct Entry {
    patch: Patch,
}

/// Why a save did not (fully) happen.
#[derive(Debug)]
pub enum SaveError {
    /// These files changed on disk since they were loaded; nothing was
    /// written. Reload, or confirm with [`Session::save_overwriting`].
    ChangedOnDisk(Vec<String>),
    /// A file could not be written. Files written before it stay written
    /// and are no longer dirty.
    Io(Diagnostic),
}

/// An open Project being edited. Holds the files in memory; nothing reaches
/// the disk until [`Session::save`].
pub struct Session {
    dir: PathBuf,
    manifest_file: String,
    split: bool,
    /// Working copy of every Project file (the manifest, `group.toml`s and
    /// the raw text of every Layout file).
    pub(super) texts: BTreeMap<String, String>,
    /// Where Layouts still refer to an Id, kept up to date per file.
    layout_index: crate::layout::LayoutIndex,
    /// The parsed active Layout, kept while its text is unchanged.
    pub(super) layout_cache: crate::layout::LayoutCache,
    /// How big files are cut into chunks for editing.
    chunking: Chunking,
    chunk_bytes: usize,
    /// What each file held on disk when last read or written by us (with
    /// LF line breaks, like the working copy: see `eol`).
    disk: BTreeMap<String, String>,
    /// The line-ending style each file had on disk, written back on save.
    /// A file we create follows the manifest's.
    eols: BTreeMap<String, crate::eol::Eol>,
    project: Project,
    index: Index,
    /// Diagnostics by the check that produced them, so a command only
    /// recomputes what it can have changed.
    store: incremental::Store,
    /// False while the Project has Diagnostics from loading split storage;
    /// then every edit re-reads the whole Project.
    fast_ok: bool,
    /// Whether the Project was read as split storage (some Group has a
    /// directory), which decides how its files merge.
    read_split: bool,
    diagnostics: Vec<Diagnostic>,
    undo: Vec<Entry>,
    redo: Vec<Entry>,
    /// Key of the undo entry that further commands with the same key merge into.
    open_key: Option<String>,
    reservations: Box<dyn IdReservations + Send>,
    /// The Layout the visualiser shows; see `Session::layout`.
    pub(super) active_layout: Option<String>,
    /// Layout files that could not even be read.
    pub(super) load_diags: Vec<Diagnostic>,
}

/// The pieces of the Project path: its folder and manifest file name.
fn locate(path: &Path) -> (PathBuf, String) {
    if path.is_dir() {
        (path.to_path_buf(), MANIFEST_FILE.to_string())
    } else {
        (
            path.parent()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or(Path::new("."))
                .to_path_buf(),
            path.file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| MANIFEST_FILE.into()),
        )
    }
}

fn io_diag(path: &str, e: &std::io::Error) -> Diagnostic {
    let mut d = diag(codes::IO, format!("cannot read {path}: {e}"), None);
    d.file = Some(path.to_string());
    d
}

/// Read the manifest and every `group.toml` under it.
fn read_files(dir: &Path, manifest: &str) -> Result<BTreeMap<String, String>, Diagnostic> {
    let mut texts = BTreeMap::new();
    let read = |rel: &str| fs::read_to_string(dir.join(rel)).map_err(|e| io_diag(rel, &e));
    texts.insert(manifest.to_string(), read(manifest)?);
    fn walk(
        dir: &Path,
        chain: &[String],
        texts: &mut BTreeMap<String, String>,
        read: &dyn Fn(&str) -> Result<String, Diagnostic>,
    ) -> Result<(), Diagnostic> {
        let here = chain.iter().fold(dir.to_path_buf(), |p, s| p.join(s));
        for name in crate::split::group_dirs(&here) {
            if chain.contains(&name) {
                continue;
            }
            let mut path = chain.to_vec();
            path.push(name);
            let rel = format!("{}/{GROUP_FILE}", path.join("/"));
            texts.insert(rel.clone(), read(&rel)?);
            walk(dir, &path, texts, read)?;
        }
        Ok(())
    }
    walk(dir, &[], &mut texts, &read)?;
    Ok(texts)
}

/// Open the Project held by `texts`.
fn open_texts(
    texts: &BTreeMap<String, String>,
    manifest: &str,
) -> (project::Opened, project::Tagged) {
    let mem = MemSource(texts);
    if mem.group_dirs(&[]).is_empty() {
        project::open_source_tagged(manifest, &texts[manifest])
    } else {
        crate::split::open_split_tagged(&mem, manifest, &texts[manifest])
    }
}

/// The Session's working files as a [`FileSource`].
struct MemSource<'a>(&'a BTreeMap<String, String>);

impl FileSource for MemSource<'_> {
    fn read(&self, rel: &str) -> std::io::Result<String> {
        self.0
            .get(rel)
            .cloned()
            .ok_or_else(|| std::io::Error::from(std::io::ErrorKind::NotFound))
    }

    fn group_dirs(&self, parent: &[String]) -> Vec<String> {
        let prefix = if parent.is_empty() {
            String::new()
        } else {
            format!("{}/", parent.join("/"))
        };
        let mut names: Vec<String> = self
            .0
            .keys()
            .filter_map(|k| {
                k.strip_prefix(&prefix)?
                    .strip_suffix(&format!("/{GROUP_FILE}"))
            })
            .filter(|n| !n.contains('/'))
            .map(String::from)
            .collect();
        names.sort();
        names
    }
}

/// Errors as comparable keys (file and line move when text is edited).
fn error_keys(diags: &[Diagnostic]) -> BTreeMap<(String, String, Option<String>), usize> {
    let mut m = BTreeMap::new();
    for d in diags.iter().filter(|d| d.is_error()) {
        *m.entry((d.code.to_string(), d.message.clone(), d.id_path.clone()))
            .or_insert(0) += 1;
    }
    m
}

fn warning_keys(diags: &[Diagnostic]) -> BTreeSet<(String, String, Option<String>)> {
    diags
        .iter()
        .filter(|d| !d.is_error())
        .map(|d| (d.code.to_string(), d.message.clone(), d.id_path.clone()))
        .collect()
}

fn chunk_all(texts: &BTreeMap<String, String>, target: usize) -> Chunking {
    texts
        .iter()
        .map(|(p, t)| (p.clone(), FileChunks::for_file(p, t, target)))
        .collect()
}

/// Install `patch` (forwards: its `after` side) into `texts` and `chunking`.
fn apply_patch(
    texts: &mut BTreeMap<String, String>,
    chunking: &mut Chunking,
    patch: &Patch,
    target: usize,
) {
    for f in &patch.files {
        match (f.chunk, &f.after) {
            (Some(i), Some(after)) => {
                let fc = chunking.get_mut(&f.path).expect("chunked file");
                let range = fc.range(i);
                texts
                    .get_mut(&f.path)
                    .expect("chunked file")
                    .replace_range(range, after);
                fc.lens[i] = after.len();
                fc.meta[i] = ChunkMeta::of_text(after);
            }
            (_, Some(after)) => {
                let chunks = match &f.lens_after {
                    Some(lens) if super::chunks::is_project_file(&f.path) => {
                        FileChunks::from_lens(after, lens.clone())
                    }
                    Some(_) => FileChunks::opaque(after.len()),
                    None => FileChunks::for_file(&f.path, after, target),
                };
                texts.insert(f.path.clone(), after.clone());
                chunking.insert(f.path.clone(), chunks);
            }
            (_, None) => {
                texts.remove(&f.path);
                chunking.remove(&f.path);
            }
        }
    }
}

fn group_path(groups: &IndexMap<String, Group>, gid: &str, prefix: &str) -> Option<String> {
    for (id, g) in groups {
        let here = if prefix.is_empty() {
            id.clone()
        } else {
            format!("{prefix}/{id}")
        };
        if id == gid {
            return Some(here);
        }
        if let Some(p) = group_path(&g.groups, gid, &here) {
            return Some(p);
        }
    }
    None
}

fn all_group_ids(groups: &IndexMap<String, Group>, out: &mut Vec<String>) {
    for (id, g) in groups {
        out.push(id.clone());
        all_group_ids(&g.groups, out);
    }
}

impl Session {
    /// Open the Project at `path` (a folder holding `kpdb.toml`, or the
    /// manifest file). Fails with the Diagnostics when it cannot be read into
    /// a model; a Project with validation errors still opens, so that edits
    /// can fix it.
    pub fn open(path: &Path) -> Result<Session, Vec<Diagnostic>> {
        // KPDB_CHUNK_BYTES is a test hook: tiny chunks exercise the chunked
        // paths on small Projects.
        let chunk_bytes = std::env::var("KPDB_CHUNK_BYTES")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(CHUNK_BYTES);
        Session::open_with_chunk_bytes(path, chunk_bytes)
    }

    /// Like [`Session::open`], cutting files into chunks of about
    /// `chunk_bytes` (see `chunks`).
    pub fn open_with_chunk_bytes(
        path: &Path,
        chunk_bytes: usize,
    ) -> Result<Session, Vec<Diagnostic>> {
        let (dir, manifest_file) = locate(path);
        let mut texts = read_files(&dir, &manifest_file).map_err(|d| vec![d])?;
        let (layouts, load_diags) = crate::layout::read_dir(&dir);
        texts.extend(layouts);
        texts.extend(crate::baseline::read_dir(&dir).0);
        let eols = crate::eol::normalize_all(&mut texts);
        let (opened, tagged) = open_texts(&texts, &manifest_file);
        let Some(project) = opened.project else {
            return Err(opened.diagnostics);
        };
        let active_layout = super::layout::initial_layout(&project, &texts);
        let split = texts.keys().any(|k| k.ends_with(GROUP_FILE));
        let chunking = chunk_all(&texts, chunk_bytes);
        let layout_index = crate::layout::LayoutIndex::build(&texts);
        Ok(Session {
            dir,
            manifest_file,
            split,
            disk: texts.clone(),
            eols,
            texts,
            layout_index,
            layout_cache: Default::default(),
            chunking,
            chunk_bytes,
            read_split: split,
            fast_ok: !tagged.iter().any(|(o, _)| *o == Owner::Loader),
            store: incremental::Store::from_tagged(tagged),
            index: Index::build(&project.manifest),
            project,
            diagnostics: opened.diagnostics,
            undo: Vec::new(),
            redo: Vec::new(),
            open_key: None,
            reservations: Box::new(NoReservations),
            active_layout,
            load_diags,
        })
    }

    pub fn project(&self) -> &Project {
        &self.project
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Undo the last edit; `false` when there is nothing to undo.
    pub fn undo(&mut self) -> Result<bool, Rejected> {
        self.open_key = None;
        let Some(entry) = self.undo.pop() else {
            return Ok(false);
        };
        self.replay(&entry.patch.inverse())?;
        self.redo.push(entry);
        Ok(true)
    }

    /// Redo the last undone edit; `false` when there is nothing to redo.
    pub fn redo(&mut self) -> Result<bool, Rejected> {
        self.open_key = None;
        let Some(entry) = self.redo.pop() else {
            return Ok(false);
        };
        self.replay(&entry.patch)?;
        self.undo.push(entry);
        Ok(true)
    }

    /// Install the `after` side of a patch recorded earlier. The stacks are
    /// linear, so the current text always equals the patch's `before`.
    fn replay(&mut self, patch: &Patch) -> Result<(), Rejected> {
        let mut next = self.texts.clone();
        let mut chunking = self.chunking.clone();
        for f in &patch.files {
            debug_assert_eq!(
                match f.chunk {
                    Some(i) => self
                        .texts
                        .get(&f.path)
                        .map(|t| &t[self.chunking[&f.path].range(i)]),
                    None => self.texts.get(&f.path).map(String::as_str),
                },
                f.before.as_deref()
            );
        }
        apply_patch(&mut next, &mut chunking, patch, self.chunk_bytes);
        self.install_patch(patch, &next, &chunking, false)?;
        self.texts = next;
        self.chunking = chunking;
        Ok(())
    }

    /// Diagnostics of the current in-memory state.
    pub fn diagnostics(&self) -> &[Diagnostic] {
        &self.diagnostics
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// The manifest's path relative to [`Session::dir`].
    pub fn manifest_path(&self) -> &str {
        &self.manifest_file
    }

    /// Paths of every Project file in the working copy, sorted.
    pub fn files(&self) -> Vec<String> {
        self.texts.keys().cloned().collect()
    }

    /// The working text of a Project file.
    pub fn file_text(&self, path: &str) -> Option<&str> {
        self.texts.get(path).map(String::as_str)
    }

    /// Whether any file differs from what is on disk (as we last saw it).
    pub fn is_dirty(&self) -> bool {
        !self.dirty_paths().is_empty()
    }

    fn dirty_paths(&self) -> Vec<String> {
        let mut paths: BTreeSet<&String> = self.texts.keys().collect();
        paths.extend(self.disk.keys());
        paths
            .into_iter()
            .filter(|p| self.texts.get(*p) != self.disk.get(*p))
            .cloned()
            .collect()
    }

    /// A file as it is on disk, with LF line breaks (like the working copy).
    fn disk_content(&self, path: &str) -> Option<String> {
        let raw = fs::read_to_string(self.dir.join(path)).ok()?;
        Some(crate::eol::normalize(&raw).into_owned())
    }

    /// The line-ending style a file is written in: its own, else the manifest's.
    pub fn eol_of(&self, path: &str) -> crate::eol::Eol {
        self.eols
            .get(path)
            .or_else(|| self.eols.get(&self.manifest_file))
            .copied()
            .unwrap_or_default()
    }

    /// The working text of a file as it is written to disk (in the file's
    /// own line-ending style). Code that writes Project files itself, such
    /// as sync, compares and writes this form.
    pub fn file_text_for_disk(&self, path: &str) -> Option<String> {
        self.texts
            .get(path)
            .map(|t| crate::eol::encode(t, self.eol_of(path)))
    }

    /// Files whose content on disk is no longer what we loaded or wrote.
    pub fn changed_on_disk(&self) -> Vec<String> {
        let mut paths: BTreeSet<&String> = self.texts.keys().collect();
        paths.extend(self.disk.keys());
        paths
            .into_iter()
            .filter(|p| self.disk_content(p) != self.disk.get(*p).cloned())
            .cloned()
            .collect()
    }

    /// Write the changed files, each atomically (temp file, then rename).
    /// Files that did not change are not touched. Refuses, writing nothing,
    /// when any file to be written changed on disk since it was loaded.
    /// Returns the files written.
    pub fn save(&mut self) -> Result<Vec<String>, SaveError> {
        let conflicts: Vec<String> = self
            .dirty_paths()
            .into_iter()
            .filter(|p| self.disk_content(p) != self.disk.get(p).cloned())
            .collect();
        if !conflicts.is_empty() {
            return Err(SaveError::ChangedOnDisk(conflicts));
        }
        self.save_overwriting()
    }

    /// Like [`Session::save`], but overwrites files changed on disk. Call
    /// this only after the user confirmed.
    pub fn save_overwriting(&mut self) -> Result<Vec<String>, SaveError> {
        self.open_key = None;
        let mut written = Vec::new();
        for path in self.dirty_paths() {
            let full = self.dir.join(&path);
            let eol = self.eol_of(&path);
            let result = match self.texts.get(&path) {
                Some(text) => write_atomic(&full, &crate::eol::encode(text, eol)),
                None => fs::remove_file(&full),
            };
            result.map_err(|e| {
                let mut d = diag(codes::IO, format!("cannot write {path}: {e}"), None);
                d.file = Some(path.clone());
                SaveError::Io(d)
            })?;
            match self.texts.get(&path) {
                Some(t) => {
                    self.eols.entry(path.clone()).or_insert(eol);
                    self.disk.insert(path.clone(), t.clone())
                }
                None => {
                    self.eols.remove(&path);
                    // drop directories a deleted Group file left empty
                    let mut dir = full.parent();
                    while let Some(d) = dir {
                        if d == self.dir || fs::remove_dir(d).is_err() {
                            break;
                        }
                        dir = d.parent();
                    }
                    self.disk.remove(&path)
                }
            };
            written.push(path);
        }
        Ok(written)
    }

    /// Re-read every file from disk, discarding unsaved edits and clearing
    /// undo and redo (an external change makes the stacks meaningless). The
    /// caller decides when: normally when the Session is not dirty, or after
    /// the user chose to discard. On failure the Session is unchanged.
    pub fn reload(&mut self) -> Result<(), Vec<Diagnostic>> {
        let mut texts = read_files(&self.dir, &self.manifest_file).map_err(|d| vec![d])?;
        let (layouts, load_diags) = crate::layout::read_dir(&self.dir);
        texts.extend(layouts);
        texts.extend(crate::baseline::read_dir(&self.dir).0);
        let eols = crate::eol::normalize_all(&mut texts);
        let (opened, tagged) = open_texts(&texts, &self.manifest_file);
        let Some(project) = opened.project else {
            return Err(opened.diagnostics);
        };
        self.eols = eols;
        self.split = texts.keys().any(|k| k.ends_with(GROUP_FILE));
        self.load_diags = load_diags;
        self.disk = texts.clone();
        self.chunking = chunk_all(&texts, self.chunk_bytes);
        self.layout_index = crate::layout::LayoutIndex::build(&texts);
        self.install(project, tagged, opened.diagnostics, &texts);
        self.texts = texts;
        self.undo.clear();
        self.redo.clear();
        self.open_key = None;
        Ok(())
    }

    /// Plug in where Baselines and Layouts refer to Ids.
    pub fn set_reservations(&mut self, r: Box<dyn IdReservations + Send>) {
        self.reservations = r;
    }

    /// An Id for a new Object derived from `text` (a db name), made unique
    /// among the Project's Object and Group Ids.
    pub fn suggest_id(&self, text: &str) -> String {
        suggest_id(&self.project, &self.index, text)
    }

    /// Everything that refers to the Object `id`: foreign keys, view
    /// dependencies, triggers, enum and sequence uses, and Layout entries
    /// (from the plugged-in [`IdReservations`]). Show this before a delete.
    pub fn impact(&self, id: &str) -> Vec<super::Reference> {
        let baselines = crate::baseline::BaselineReservations::new(&self.texts);
        let files = crate::layout::Both(&self.layout_index, &baselines);
        let reservations = crate::layout::Both(&files, self.reservations.as_ref());
        super::delete::impact_indexed(&self.project, &self.index, &reservations, id)
    }

    /// Apply a command. On success the edit is held in memory and can be
    /// undone; on rejection nothing changed.
    pub fn apply(&mut self, cmd: &dyn Command) -> Result<Applied, Rejected> {
        self.apply_keyed(cmd, None)
    }

    /// Like [`Session::apply`], but consecutive commands with the same `key`
    /// share one undo step (a drag, or typing into one field): the step goes
    /// back to the state before the first of them. Any other command, an
    /// undo, redo, save or [`Session::end_coalescing`] ends the run.
    pub fn apply_coalescing(&mut self, cmd: &dyn Command, key: &str) -> Result<Applied, Rejected> {
        self.apply_keyed(cmd, Some(key))
    }

    /// End the current coalescing run, so the next command starts a new step.
    pub fn end_coalescing(&mut self) {
        self.open_key = None;
    }

    fn apply_keyed(&mut self, cmd: &dyn Command, key: Option<&str>) -> Result<Applied, Rejected> {
        let baseline_reservations = crate::baseline::BaselineReservations::new(&self.texts);
        let file_reservations = crate::layout::Both(&self.layout_index, &baseline_reservations);
        let reservations = crate::layout::Both(&file_reservations, self.reservations.as_ref());
        let mut tx = Tx {
            texts: &self.texts,
            layout_cache: &self.layout_cache,
            chunking: &self.chunking,
            docs: BTreeMap::new(),
            created: BTreeMap::new(),
            inserted: BTreeSet::new(),
            removed: BTreeSet::new(),
            project: &self.project,
            index: &self.index,
            manifest_file: &self.manifest_file,
            split: self.split,
            reservations: &reservations,
            active_layout: self.active_layout.as_deref(),
            warnings: Vec::new(),
        };
        let changed_ids = cmd.apply(&mut tx).map_err(|d| Rejected {
            diagnostics: vec![d],
        })?;
        let warnings = std::mem::take(&mut tx.warnings);
        let edits = tx.finish();

        let mut patch = Patch::default();
        for (path, chunk, after) in edits.chunks {
            let fc = &self.chunking[&path];
            let whole = &self.texts[&path];
            let (chunk, before) = if fc.count() == 1 {
                (None, whole.clone())
            } else {
                (Some(chunk), whole[fc.range(chunk)].to_string())
            };
            let (lens_before, lens_after) = if chunk.is_none() {
                (Some(vec![before.len()]), Some(vec![after.len()]))
            } else {
                (None, None)
            };
            patch.files.push(FilePatch {
                path,
                chunk,
                before: Some(before),
                after: Some(after),
                lens_before,
                lens_after,
            });
        }
        for (path, after) in edits.created {
            let lens_after = FileChunks::for_file(&path, &after, self.chunk_bytes).lens;
            patch.files.push(FilePatch {
                before: self.texts.get(&path).cloned(),
                lens_before: self.chunking.get(&path).map(|c| c.lens.clone()),
                path,
                chunk: None,
                after: Some(after),
                lens_after: Some(lens_after),
            });
        }
        for path in edits.removed {
            if let Some(before) = self.texts.get(&path) {
                patch.files.push(FilePatch {
                    before: Some(before.clone()),
                    lens_before: self.chunking.get(&path).map(|c| c.lens.clone()),
                    path,
                    chunk: None,
                    after: None,
                    lens_after: None,
                });
            }
        }
        let mut next = self.texts.clone();
        let mut next_chunking = self.chunking.clone();
        apply_patch(&mut next, &mut next_chunking, &patch, self.chunk_bytes);

        let mut warnings = warnings;
        warnings.extend(self.install_patch(&patch, &next, &next_chunking, true)?);

        let mut files: Vec<String> = Vec::new();
        for f in &patch.files {
            if !files.contains(&f.path) {
                files.push(f.path.clone());
            }
        }
        if !patch.is_empty() {
            let mut merge =
                key.is_some() && self.open_key.as_deref() == key && !self.undo.is_empty();
            if merge {
                // whole-file and per-chunk patches of one file do not merge
                let last = self.undo.last().expect("checked non-empty");
                merge = !patch.files.iter().any(|f| {
                    last.patch
                        .files
                        .iter()
                        .any(|o| o.path == f.path && o.chunk.is_some() != f.chunk.is_some())
                });
            }
            if merge {
                let last = self.undo.last_mut().expect("checked non-empty");
                for f in patch.files {
                    match last
                        .patch
                        .files
                        .iter_mut()
                        .find(|o| o.path == f.path && o.chunk == f.chunk)
                    {
                        Some(o) => {
                            o.after = f.after;
                            o.lens_after = f.lens_after;
                        }
                        None => last.patch.files.push(f),
                    }
                }
                if last.patch.files.iter().all(|f| f.before == f.after) {
                    self.undo.pop();
                }
            } else {
                self.undo.push(Entry { patch });
            }
            self.redo.clear();
        }
        self.open_key = key.map(String::from);
        self.texts = next;
        self.chunking = next_chunking;
        Ok(Applied {
            changed_ids,
            files,
            warnings,
        })
    }
}

fn suggest_id(project: &Project, index: &Index, text: &str) -> String {
    let base = slugify(text);
    let taken =
        |id: &str| crate::validate::is_object(&project.manifest, id) || index.groups().contains(id);
    let mut id = base.clone();
    let mut n = 2;
    while taken(&id) {
        id = format!("{base}_{n}");
        n += 1;
    }
    id
}

/// What a finished command changed, before it is turned into a [`Patch`].
pub(super) struct Edits {
    /// Edited chunks: (file, chunk, new text of the chunk).
    pub chunks: Vec<(String, usize, String)>,
    /// Files created or replaced whole: (path, new text).
    pub created: Vec<(String, String)>,
    pub removed: BTreeSet<String>,
}

/// The working state a command edits. Chunks are parsed on first use (see
/// `chunks`); after the command returns, every chunk whose text differs
/// becomes part of the [`Patch`].
pub struct Tx<'a> {
    texts: &'a BTreeMap<String, String>,
    layout_cache: &'a crate::layout::LayoutCache,
    chunking: &'a Chunking,
    docs: BTreeMap<(String, usize), DocumentMut>,
    /// Files this command created (or re-created after removing them).
    created: BTreeMap<String, DocumentMut>,
    /// Documents an insert has already made non-empty and newline-ended.
    inserted: BTreeSet<(String, usize)>,
    removed: BTreeSet<String>,
    project: &'a Project,
    index: &'a Index,
    manifest_file: &'a str,
    split: bool,
    reservations: &'a dyn IdReservations,
    active_layout: Option<&'a str>,
    warnings: Vec<Diagnostic>,
}

fn parse_doc(path: &str, text: &str) -> Result<DocumentMut, Diagnostic> {
    text.parse::<DocumentMut>()
        .map_err(|e| diag(codes::UNSUPPORTED_SHAPE, format!("{path}: {e}"), None))
}

/// The header line a chunk after the first is parsed behind.
const SENTINEL: &str = "[__kpdb_chunk__]\n";

/// The text of an edited chunk, without its sentinel.
fn render_chunk(idx: usize, doc: &DocumentMut) -> String {
    let text = doc.to_string();
    if idx > 0 {
        if let Some(rest) = text.strip_prefix(SENTINEL) {
            return rest.to_string();
        }
    }
    text
}

fn no_file(path: &str) -> Diagnostic {
    diag(codes::NOT_FOUND, format!("no such file `{path}`"), None)
}

impl Tx<'_> {
    /// The Project as it was before this command.
    pub fn project(&self) -> &Project {
        self.project
    }

    /// The Layout the visualiser shows, if any: Object moves rebase it too.
    pub fn active_layout(&self) -> Option<&str> {
        self.active_layout
    }

    pub fn manifest_file(&self) -> &str {
        self.manifest_file
    }

    pub fn is_split(&self) -> bool {
        self.split
    }

    fn chunk_count(&self, file: &str) -> usize {
        self.chunking.get(file).map_or(1, FileChunks::count)
    }

    /// Run `f` on what chunk `idx` of `file` holds now, including edits made
    /// so far (without copying the stored metadata).
    fn with_meta<T>(&self, file: &str, idx: usize, f: impl FnOnce(&ChunkMeta) -> T) -> T {
        if let Some(doc) = self.docs.get(&(file.to_string(), idx)) {
            return f(&ChunkMeta::of_table(doc.as_table()));
        }
        if let Some(Some(m)) = self.chunking.get(file).map(|fc| &fc.meta[idx]) {
            return f(m);
        }
        let text = self.chunk_text(file, idx).unwrap_or_default();
        f(&ChunkMeta::of_text(&text).unwrap_or_default())
    }

    /// The original text of a chunk.
    fn chunk_text(&self, file: &str, idx: usize) -> Option<String> {
        let text = self.texts.get(file)?;
        Some(match self.chunking.get(file) {
            Some(fc) => text[fc.range(idx)].to_string(),
            None => text.clone(),
        })
    }

    /// The chunk of `file` that holds what `path` addresses: the Object for
    /// `[section, id, ...]`, else the chunk with that top-level key.
    fn chunk_for_path(&self, file: &str, path: &[&str]) -> usize {
        let n = self.chunk_count(file);
        if n == 1 || path.is_empty() {
            return 0;
        }
        let object = path.len() >= 2 && super::chunks::section_kind(path[0]).is_some();
        (0..n)
            .find(|&i| {
                self.with_meta(file, i, |m| {
                    if object {
                        m.has_object(path[0], path[1])
                    } else {
                        m.tops.iter().any(|t| t == path[0])
                    }
                })
            })
            .unwrap_or(0)
    }

    /// The chunk a new table goes into: right after the last table under
    /// the first of `anchors` that exists, else at the end of the file.
    fn chunk_for_insert(&self, file: &str, anchors: &[&[&str]]) -> usize {
        let n = self.chunk_count(file);
        if n == 1 {
            return 0;
        }
        for a in anchors {
            let Some(first) = a.first() else { continue };
            let object_section = super::chunks::section_kind(first).is_some();
            let found = (0..n).rev().find(|&i| {
                self.with_meta(file, i, |m| match (object_section, a.len()) {
                    (true, 1) => m.objs.iter().any(|(k, _)| k.section() == *first),
                    (true, _) => m.has_object(first, a[1]),
                    (false, _) => m.tops.iter().any(|t| t == first),
                })
            });
            if let Some(i) = found {
                return i;
            }
        }
        n - 1
    }

    fn chunk_doc(&mut self, file: &str, idx: usize) -> Result<&mut DocumentMut, Diagnostic> {
        let key = (file.to_string(), idx);
        if !self.docs.contains_key(&key) {
            let text = self.chunk_text(file, idx).ok_or_else(|| no_file(file))?;
            // A chunk after the first is parsed behind a sentinel table, so
            // that toml_edit renders a table made explicit at its start with
            // the blank line it would have in the middle of the whole file.
            let text = if idx > 0 {
                format!("{SENTINEL}{text}")
            } else {
                text
            };
            self.docs.insert(key.clone(), parse_doc(file, &text)?);
        }
        Ok(self.docs.get_mut(&key).expect("just inserted"))
    }

    /// The editable document at the end of `file`: where text appended to the
    /// file goes. For a small file that is the whole file.
    pub fn doc_at_end(&mut self, file: &str) -> Result<&mut DocumentMut, Diagnostic> {
        if self.created.contains_key(file) {
            return Ok(self.created.get_mut(file).expect("checked"));
        }
        if self.removed.contains(file) || !self.texts.contains_key(file) {
            return Err(no_file(file));
        }
        let last = self.chunk_count(file) - 1;
        self.chunk_doc(file, last)
    }

    /// The editable document that holds what `path` addresses in `file`:
    /// the Object `[section, id, ...]`, a `groups` or `order` table, a
    /// top-level key. For a small file that is the whole file.
    pub fn doc_at(&mut self, file: &str, path: &[&str]) -> Result<&mut DocumentMut, Diagnostic> {
        if self.created.contains_key(file) {
            return Ok(self.created.get_mut(file).expect("checked"));
        }
        if self.removed.contains(file) || !self.texts.contains_key(file) {
            return Err(no_file(file));
        }
        let idx = self.chunk_for_path(file, path);
        self.chunk_doc(file, idx)
    }

    /// Insert `new` as `parent_path.key` (see `edit::insert_table`) into the
    /// chunk that holds the first of `anchors` that exists.
    pub(crate) fn insert_table(
        &mut self,
        file: &str,
        parent_path: &[&str],
        key: &str,
        new: toml_edit::Table,
        anchors: &[&[&str]],
    ) -> Result<(), Diagnostic> {
        let idx = if self.created.contains_key(file) {
            usize::MAX
        } else {
            if self.removed.contains(file) || !self.texts.contains_key(file) {
                return Err(no_file(file));
            }
            self.chunk_for_insert(file, anchors)
        };
        let done = self.inserted.contains(&(file.to_string(), idx));
        let doc = if idx == usize::MAX {
            self.created.get_mut(file).expect("checked")
        } else {
            self.chunk_doc(file, idx)?
        };
        super::edit::insert_table_checked(doc, parent_path, key, new, anchors, done)?;
        self.inserted.insert((file.to_string(), idx));
        Ok(())
    }

    /// Every Project file as of now: existing ones, plus created, minus removed.
    pub fn files(&self) -> Vec<String> {
        let mut paths: BTreeSet<String> = self.texts.keys().cloned().collect();
        paths.extend(self.created.keys().cloned());
        paths.retain(|p| !self.removed.contains(p));
        paths.into_iter().collect()
    }

    /// The current text of a file, including edits made so far in this command.
    /// The parsed Layout `name` as it was before this command, when the
    /// command has not touched its file (`None` otherwise, or when there is
    /// no such file). Kept between commands, so a drag does not parse the
    /// Layout again for every step.
    pub fn committed_layout(
        &self,
        name: &str,
    ) -> Option<std::sync::Arc<Result<crate::layout::LayoutFile, Diagnostic>>> {
        let path = crate::layout::path_of(name);
        if self.created.contains_key(&path)
            || self.removed.contains(&path)
            || self.docs.keys().any(|(f, _)| *f == path)
        {
            return None;
        }
        let text = self.texts.get(&path)?;
        Some(self.layout_cache.parse(&path, text))
    }

    pub fn file_text(&self, path: &str) -> Option<String> {
        if let Some(d) = self.created.get(path) {
            return Some(d.to_string());
        }
        if self.removed.contains(path) {
            return None;
        }
        let whole = self.texts.get(path)?;
        let n = self.chunk_count(path);
        if !(0..n).any(|i| self.docs.contains_key(&(path.to_string(), i))) {
            return Some(whole.clone());
        }
        let mut out = String::with_capacity(whole.len());
        for i in 0..n {
            match self.docs.get(&(path.to_string(), i)) {
                Some(d) => out.push_str(&render_chunk(i, d)),
                None => out.push_str(&self.chunk_text(path, i).unwrap_or_default()),
            }
        }
        Some(out)
    }

    /// Create a new file (for a new Group in split storage).
    pub fn create_file(&mut self, path: &str, text: &str) -> Result<(), Diagnostic> {
        if self.file_text(path).is_some() {
            return Err(diag(
                codes::ALREADY_EXISTS,
                format!("file `{path}` already exists"),
                None,
            ));
        }
        let doc = parse_doc(path, text)?;
        self.removed.remove(path);
        self.docs.retain(|(f, _), _| f != path);
        self.created.insert(path.to_string(), doc);
        Ok(())
    }

    /// Delete a file (a Group's `group.toml`); the deletion is part of the Patch.
    pub fn remove_file(&mut self, path: &str) {
        self.created.remove(path);
        self.docs.retain(|(f, _), _| f != path);
        self.removed.insert(path.to_string());
    }

    /// Like [`Tx::doc_at`] for a small whole file, but a file that does not
    /// exist yet starts as `initial` (it becomes a new file when the command
    /// succeeds).
    pub fn doc_mut_or_new(
        &mut self,
        path: &str,
        initial: &str,
    ) -> Result<&mut DocumentMut, Diagnostic> {
        if !self.created.contains_key(path) && !self.texts.contains_key(path) {
            let doc = parse_doc(path, initial)?;
            self.created.insert(path.to_string(), doc);
        }
        self.doc_at(path, &[])
    }

    /// Paths of every file the Session holds (not those a command created).
    pub fn paths(&self) -> Vec<String> {
        self.texts.keys().cloned().collect()
    }

    /// What the command changed.
    pub(super) fn finish(self) -> Edits {
        let mut chunks = Vec::new();
        for ((file, idx), doc) in self.docs {
            let after = render_chunk(idx, &doc);
            let before = &self.texts[&file];
            let before = match self.chunking.get(&file) {
                Some(fc) => &before[fc.range(idx)],
                None => before.as_str(),
            };
            if before != after {
                chunks.push((file, idx, after));
            }
        }
        let created = self
            .created
            .into_iter()
            .map(|(p, d)| (p, d.to_string()))
            .filter(|(p, t)| self.texts.get(p) != Some(t))
            .collect();
        Edits {
            chunks,
            created,
            removed: self.removed,
        }
    }

    /// Report a non-blocking warning with the result.
    pub fn warn(&mut self, id_path: &str, code: &'static str, message: String) {
        self.warnings.push(Diagnostic {
            severity: Severity::Warning,
            code,
            message,
            file: None,
            line: None,
            id_path: Some(id_path.to_string()),
        });
    }

    /// Warn when a Baseline or Layout still refers to `id`.
    pub fn check_reserved(&mut self, id: &str) {
        let refs = self.reservations.references(id);
        if !refs.is_empty() {
            self.warn(
                id,
                codes::ID_STILL_REFERENCED,
                format!("Id `{id}` is still referred to by {}", refs.join(", ")),
            );
        }
    }

    pub fn suggest_id(&self, text: &str) -> String {
        suggest_id(self.project, self.index, text)
    }

    /// Whether a Group with this Id exists.
    pub fn has_group(&self, id: &str) -> bool {
        self.index.groups().contains(id)
    }

    /// The Ids of the Objects inside any of the Groups `groups`, in the
    /// order a listing gives them (kind, then file order).
    pub fn objects_in_groups(&self, groups: &[String]) -> Vec<String> {
        let m = &self.project.manifest;
        let mut found: Vec<(ObjectKind, usize, &str)> = Vec::new();
        for g in groups {
            for (kind, id) in self.index.members(g) {
                found.push((*kind, crate::index::position(m, *kind, id), id));
            }
        }
        found.sort();
        found.dedup();
        found.into_iter().map(|(_, _, id)| id.to_string()).collect()
    }

    /// Everything that refers to `id`, as of before this command.
    pub fn impact(&self, id: &str) -> Vec<super::Reference> {
        super::delete::impact_indexed(self.project, self.index, self.reservations, id)
    }

    /// The file that holds Objects of `group` (`None`: the Project root). In
    /// a single-file Project that is always the manifest.
    pub fn group_file(&self, group: Option<&str>) -> Result<String, Diagnostic> {
        if !self.split {
            if let Some(g) = group {
                let mut ids = Vec::new();
                all_group_ids(&self.project.manifest.groups, &mut ids);
                if !ids.iter().any(|i| i == g) {
                    return Err(not_found_group(g));
                }
            }
            return Ok(self.manifest_file.to_string());
        }
        match group {
            None => Ok(self.manifest_file.to_string()),
            Some(g) => group_path(&self.project.manifest.groups, g, "")
                .map(|p| format!("{p}/{GROUP_FILE}"))
                .ok_or_else(|| not_found_group(g)),
        }
    }

    /// The file holding an existing Table.
    pub fn table_file(&self, id: &str) -> Result<String, Diagnostic> {
        let t = self.project.manifest.tables.get(id).ok_or_else(|| {
            diag(
                codes::NOT_FOUND,
                format!("no Table with Id `{id}`"),
                Some(id.to_string()),
            )
        })?;
        self.group_file(t.group.as_deref())
    }

    /// Keep the manifest's `[order]` list for `section` in step with a new Object.
    pub fn order_add(&mut self, section: &str, id: &str) -> Result<(), Diagnostic> {
        let manifest = self.manifest_file.to_string();
        let doc = self.doc_at(&manifest, &[crate::split::ORDER_KEY])?;
        if let Some(arr) = order_list(doc, section) {
            arr.push(id);
        }
        Ok(())
    }

    /// Drop a removed Object from the `[order]` list.
    pub fn order_remove(&mut self, section: &str, id: &str) -> Result<(), Diagnostic> {
        let manifest = self.manifest_file.to_string();
        let doc = self.doc_at(&manifest, &[crate::split::ORDER_KEY])?;
        if let Some(arr) = order_list(doc, section) {
            let found = arr.iter().position(|v| v.as_str() == Some(id));
            if let Some(i) = found {
                arr.remove(i);
            }
        }
        Ok(())
    }
}

fn order_list<'d>(doc: &'d mut DocumentMut, section: &str) -> Option<&'d mut toml_edit::Array> {
    let item = doc
        .as_table_mut()
        .get_mut(crate::split::ORDER_KEY)?
        .as_table_like_mut()?
        .get_mut(section)?;
    match item {
        Item::Value(v) => v.as_array_mut().filter(|a| !a.is_empty()),
        _ => None,
    }
}

fn not_found_group(g: &str) -> Diagnostic {
    diag(
        codes::NOT_FOUND,
        format!("no Group with Id `{g}`"),
        Some(g.to_string()),
    )
}

/// Write `text` to a temp file next to `path`, then rename it into place, so
/// a crash leaves either the old or the new file, never half of one.
fn write_atomic(path: &Path, text: &str) -> std::io::Result<()> {
    use std::io::Write;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let tmp = path.with_file_name(format!(".{name}.kpdb-tmp"));
    let result = (|| {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(text.as_bytes())?;
        f.sync_all()?;
        fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

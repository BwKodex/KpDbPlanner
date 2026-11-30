//! `kpdb migrate`: forward-only upgrades of a Project's Format version.
//!
//! A migration is a chain of [`Step`]s, each taking the Project from one
//! Format version to the next. Steps edit every TOML file of the Project as
//! `toml_edit` documents, so comments and key order survive. The whole chain
//! runs in memory; only when every step succeeded are the changed files
//! written, each through a temporary file and a rename, with the manifest
//! last. A failure before the first rename changes nothing; a failure during
//! the renames restores the files already replaced.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use toml_edit::{DocumentMut, Item, Table, Value};

use crate::diagnostic::Diagnostic;
use crate::lifecycle::{codes, lifecycle_diag};
use crate::project::{CURRENT_FORMAT_VERSION, MANIFEST_FILE};
use crate::split::GROUP_FILE;

/// Every TOML file of the Project being migrated, by path relative to the
/// Project folder (`/` separators), in path order.
pub type Files = BTreeMap<String, DocumentMut>;

/// One step: Format version `from` to `to`.
#[derive(Clone)]
pub struct Step {
    pub from: u32,
    pub to: u32,
    /// One line for the report.
    pub description: &'static str,
    /// Edits the documents. The engine sets `format_version` afterwards.
    pub apply: fn(&mut Files) -> Result<(), String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Compute and report; write nothing.
    Check,
    Apply,
}

/// One file a migration changes.
#[derive(Debug, Clone)]
pub struct FileChange {
    pub file: String,
    pub before: String,
    pub after: String,
}

impl FileChange {
    /// Changed lines as `-`/`+` pairs with 1-based line numbers. Edits that
    /// keep the line count are paired line by line; anything else shows the
    /// differing middle block.
    pub fn diff(&self) -> Vec<String> {
        let old: Vec<&str> = self.before.lines().collect();
        let new: Vec<&str> = self.after.lines().collect();
        let mut out = Vec::new();
        if old.len() == new.len() {
            for (i, (o, n)) in old.iter().zip(&new).enumerate() {
                if o != n {
                    out.push(format!("{}: - {o}", i + 1));
                    out.push(format!("{}: + {n}", i + 1));
                }
            }
            return out;
        }
        let pre = old.iter().zip(&new).take_while(|(a, b)| a == b).count();
        let suf = old[pre..]
            .iter()
            .rev()
            .zip(new[pre..].iter().rev())
            .take_while(|(a, b)| a == b)
            .count();
        for (i, o) in old[pre..old.len() - suf].iter().enumerate() {
            out.push(format!("{}: - {o}", pre + i + 1));
        }
        for (i, n) in new[pre..new.len() - suf].iter().enumerate() {
            out.push(format!("{}: + {n}", pre + i + 1));
        }
        out
    }
}

#[derive(Debug)]
pub struct MigrationReport {
    pub from: u32,
    pub to: u32,
    /// Descriptions of the steps run (or that would run), in order.
    pub steps: Vec<String>,
    /// Files that change (or changed), in path order.
    pub changes: Vec<FileChange>,
    /// True once the changes are on disk.
    pub written: bool,
}

/// The migration steps shipped with this build. Format version 1 is the
/// first, so there are none yet.
///
/// Debug builds add [`test_step`] (1 to 2) when `KPDB_TEST_MIGRATION` is set,
/// so the golden fixtures can exercise the engine end to end.
pub fn registry() -> Vec<Step> {
    #[allow(unused_mut)]
    let mut steps = Vec::new();
    #[cfg(debug_assertions)]
    if std::env::var_os("KPDB_TEST_MIGRATION").is_some() {
        steps.push(test_step());
    }
    steps
}

/// A step that renames every `display_name` key to `label`, in every file.
/// It exists to exercise the engine (and downstream tests), not for real use.
pub fn test_step() -> Step {
    fn apply(files: &mut Files) -> Result<(), String> {
        for doc in files.values_mut() {
            rename_key_everywhere(doc.as_table_mut(), "display_name", "label");
        }
        Ok(())
    }
    Step {
        from: 1,
        to: 2,
        description: "test step: rename `display_name` to `label`",
        apply,
    }
}

/// Rename `old` to `new` in `table` keeping its position, value formatting
/// and the comments attached to the key. No-op if `old` is absent or `new`
/// already exists.
pub fn rename_key(table: &mut Table, old: &str, new: &str) {
    if !table.contains_key(old) || table.contains_key(new) {
        return;
    }
    let entries: Vec<(toml_edit::Key, Item)> = table
        .iter()
        .map(|(k, v)| (table.key(k).expect("key of an entry").clone(), v.clone()))
        .collect();
    table.clear();
    for (key, item) in entries {
        if key.get() == old {
            let renamed = toml_edit::Key::new(new).with_leaf_decor(key.leaf_decor().clone());
            table.insert_formatted(&renamed, item);
        } else {
            table.insert_formatted(&key, item);
        }
    }
}

/// [`rename_key`] in `table` and every table nested in it (inline tables and
/// arrays of tables included).
pub fn rename_key_everywhere(table: &mut Table, old: &str, new: &str) {
    rename_key(table, old, new);
    for (_, item) in table.iter_mut() {
        match item {
            Item::Table(t) => rename_key_everywhere(t, old, new),
            Item::ArrayOfTables(a) => {
                for t in a.iter_mut() {
                    rename_key_everywhere(t, old, new);
                }
            }
            _ => {}
        }
    }
}

fn fail(message: String, file: Option<&str>) -> Vec<Diagnostic> {
    let mut d = lifecycle_diag(codes::MIGRATE_FAILED, message);
    d.file = file.map(str::to_string);
    vec![d]
}

fn manifest_path(path: &Path) -> (PathBuf, PathBuf) {
    if path.is_dir() {
        (path.to_path_buf(), path.join(MANIFEST_FILE))
    } else {
        (
            path.parent()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or(Path::new("."))
                .to_path_buf(),
            path.to_path_buf(),
        )
    }
}

/// Files a migration may edit: the manifest, every `group.toml`, and the
/// TOML files in `layouts/` and `sync/`.
fn project_files(dir: &Path) -> Vec<String> {
    fn walk(base: &Path, dir: &Path, out: &mut Vec<String>) {
        let Ok(rd) = fs::read_dir(dir) else { return };
        let mut entries: Vec<_> = rd.filter_map(Result::ok).collect();
        entries.sort_by_key(|e| e.file_name());
        for e in entries {
            let p = e.path();
            let name = e.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') || !p.is_dir() {
                continue;
            }
            let rel = |p: &Path| {
                p.strip_prefix(base)
                    .unwrap()
                    .components()
                    .map(|c| c.as_os_str().to_string_lossy().into_owned())
                    .collect::<Vec<_>>()
                    .join("/")
            };
            if matches!(name.as_str(), "layouts" | "sync") && dir == base {
                let Ok(inner) = fs::read_dir(&p) else {
                    continue;
                };
                for f in inner.filter_map(Result::ok) {
                    let fp = f.path();
                    if fp.extension().is_some_and(|x| x == "toml") && fp.is_file() {
                        out.push(rel(&fp));
                    }
                }
            } else if p.join(GROUP_FILE).is_file() {
                out.push(rel(&p.join(GROUP_FILE)));
                walk(base, &p, out);
            }
        }
    }
    let mut out = vec![MANIFEST_FILE.to_string()];
    walk(dir, dir, &mut out);
    out.sort();
    out.dedup();
    out
}

fn set_format_version(doc: &mut DocumentMut, v: u32) {
    match doc.get_mut("format_version") {
        Some(Item::Value(old)) => {
            let decor = old.decor().clone();
            let mut new = Value::from(v as i64);
            *new.decor_mut() = decor;
            *old = new;
        }
        _ => {
            doc.insert("format_version", toml_edit::value(v as i64));
        }
    }
}

/// Upgrade (or, with [`Mode::Check`], preview upgrading) the Project at
/// `path` along `steps`. `steps` is normally [`registry()`].
pub fn migrate(
    path: &Path,
    steps: &[Step],
    mode: Mode,
) -> Result<MigrationReport, Vec<Diagnostic>> {
    let (dir, manifest) = manifest_path(path);
    let version = read_version(&manifest);
    let latest = steps
        .iter()
        .map(|s| s.to)
        .max()
        .unwrap_or(0)
        .max(CURRENT_FORMAT_VERSION);
    let from = match version {
        Some(v) if v >= 1 && v <= latest as i64 => v as u32,
        // Missing, invalid or newer: the normal open path words the refusal.
        _ => {
            let opened = crate::project::open(&manifest);
            return Err(if opened.diagnostics.is_empty() {
                fail("cannot determine format_version".into(), None)
            } else {
                opened.diagnostics
            });
        }
    };

    // Build the chain from `from` up to `latest`.
    let mut chain: Vec<&Step> = Vec::new();
    let mut cur = from;
    while cur < latest {
        match steps.iter().find(|s| s.from == cur) {
            Some(s) if s.to > cur => {
                chain.push(s);
                cur = s.to;
            }
            _ => {
                return Err(vec![lifecycle_diag(
                    codes::NO_MIGRATION_PATH,
                    format!(
                        "no migration step from format_version {cur} towards {latest}; \
                         this kpdb cannot upgrade the Project"
                    ),
                )]);
            }
        }
    }
    if chain.is_empty() {
        // Nothing to upgrade, but an out-of-date guide kpdb wrote is refreshed.
        let changes: Vec<FileChange> = crate::lifecycle::guide_refresh(&dir, from)
            .into_iter()
            .collect();
        let written = mode == Mode::Apply && !changes.is_empty();
        if written {
            commit(&dir, &changes)
                .map_err(|m| fail(format!("{m}; the Project was left unchanged"), None))?;
        }
        return Ok(MigrationReport {
            from,
            to: from,
            steps: Vec::new(),
            changes,
            written,
        });
    }

    // Load every file.
    let mut before: BTreeMap<String, String> = BTreeMap::new();
    let mut files = Files::new();
    for rel in project_files(&dir) {
        let src = fs::read_to_string(dir.join(&rel))
            .map_err(|e| fail(format!("cannot read {rel}: {e}"), Some(&rel)))?;
        // the TOML library works on LF; a file is written back in its own style
        let doc = crate::eol::normalize(&src)
            .parse::<DocumentMut>()
            .map_err(|e| fail(format!("invalid TOML: {}", e.message()), Some(&rel)))?;
        before.insert(rel.clone(), src);
        files.insert(rel, doc);
    }

    // Run the chain in memory.
    for step in &chain {
        (step.apply)(&mut files).map_err(|m| {
            fail(
                format!(
                    "migration step {} to {} failed: {m}; no file was changed",
                    step.from, step.to
                ),
                None,
            )
        })?;
        if let Some(doc) = files.get_mut(MANIFEST_FILE) {
            set_format_version(doc, step.to);
        }
    }

    let mut changes = Vec::new();
    for (rel, doc) in &files {
        let after = doc.to_string();
        if after != crate::eol::normalize(&before[rel]) {
            changes.push(FileChange {
                file: rel.clone(),
                before: before[rel].clone(),
                after: crate::eol::encode(&after, crate::eol::detect(&before[rel])),
            });
        }
    }
    // The guide kpdb wrote follows the format version, in the same commit.
    changes.extend(crate::lifecycle::guide_refresh(&dir, latest));
    let written = mode == Mode::Apply;
    if written {
        commit(&dir, &changes)
            .map_err(|m| fail(format!("{m}; the Project was left unchanged"), None))?;
    }
    Ok(MigrationReport {
        from,
        to: latest,
        steps: chain.iter().map(|s| s.description.to_string()).collect(),
        changes,
        written,
    })
}

fn read_version(manifest: &Path) -> Option<i64> {
    let src = fs::read_to_string(manifest).ok()?;
    src.parse::<DocumentMut>()
        .ok()?
        .get("format_version")?
        .as_integer()
}

/// Write all changes: stage every file as a sibling temporary, then rename
/// them over the originals (manifest last). Any failure undoes what was done.
pub(crate) fn commit(dir: &Path, changes: &[FileChange]) -> Result<(), String> {
    let tmp_of = |rel: &str| dir.join(format!("{rel}.kpdb-tmp"));
    let mut staged: Vec<&FileChange> = Vec::new();
    for c in changes {
        let tmp = tmp_of(&c.file);
        if let Err(e) = fs::write(&tmp, &c.after) {
            for s in &staged {
                let _ = fs::remove_file(tmp_of(&s.file));
            }
            let _ = fs::remove_file(&tmp);
            return Err(format!("cannot stage {}: {e}", c.file));
        }
        staged.push(c);
    }
    let mut order: Vec<&FileChange> = changes.iter().collect();
    order.sort_by_key(|c| c.file == MANIFEST_FILE);
    let mut done: Vec<&FileChange> = Vec::new();
    for c in order {
        if let Err(e) = fs::rename(tmp_of(&c.file), dir.join(&c.file)) {
            for d in &done {
                let _ = fs::write(dir.join(&d.file), &d.before);
            }
            for s in changes {
                let _ = fs::remove_file(tmp_of(&s.file));
            }
            return Err(format!("cannot replace {}: {e}", c.file));
        }
        done.push(c);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn staging_failure_leaves_every_file_and_no_temporaries() {
        let dir = std::env::temp_dir().join(format!("kpdb-commit-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("kpdb.toml"), "old").unwrap();
        let change = |file: &str| FileChange {
            file: file.into(),
            before: "old".into(),
            after: "new".into(),
        };
        // The second file's folder does not exist, so staging it fails.
        let err = commit(&dir, &[change("kpdb.toml"), change("missing/group.toml")]);
        assert!(err.is_err());
        assert_eq!(fs::read_to_string(dir.join("kpdb.toml")).unwrap(), "old");
        let leftovers: Vec<_> = fs::read_dir(&dir).unwrap().collect();
        assert_eq!(leftovers.len(), 1, "{leftovers:?}");
    }
}

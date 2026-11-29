//! Writing several files all-or-nothing.
//!
//! Everything is staged first (parent folders created, every new content
//! written to a temporary file next to its target); only when staging
//! worked are the files renamed into place, one by one. A failure in
//! either step undoes what was done, so afterwards the files are exactly as
//! before. Each write names the content it expects to replace; if a file
//! changed meanwhile nothing is written.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// One file to write or delete.
#[derive(Debug, Clone)]
pub struct Write {
    pub path: PathBuf,
    /// The new content; `None` deletes the file.
    pub content: Option<String>,
    /// What the file must hold right now (`None`: it must not exist). A
    /// mismatch means somebody else changed it: nothing is written.
    pub expected: Option<String>,
}

#[derive(Debug)]
pub enum CommitError {
    /// These files are not what the sync read; nothing was written.
    ChangedOnDisk(Vec<PathBuf>),
    /// A file could not be written; everything was rolled back.
    Io { path: PathBuf, source: io::Error },
}

impl std::fmt::Display for CommitError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CommitError::ChangedOnDisk(p) => write!(
                f,
                "files changed on disk meanwhile, nothing written: {}",
                p.iter()
                    .map(|p| p.to_string_lossy().replace('\\', "/"))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            CommitError::Io { path, source } => write!(
                f,
                "cannot write {} ({source}); nothing was changed",
                path.to_string_lossy().replace('\\', "/")
            ),
        }
    }
}

fn temp_of(path: &Path) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(format!(".kpdb-tmp-{}", std::process::id()));
    path.with_file_name(name)
}

fn current(path: &Path) -> Option<String> {
    fs::read_to_string(path).ok()
}

/// Write every file, or none. Returns the paths written.
pub fn commit(writes: &[Write]) -> Result<Vec<PathBuf>, CommitError> {
    let changed: Vec<PathBuf> = writes
        .iter()
        .filter(|w| current(&w.path) != w.expected)
        .map(|w| w.path.clone())
        .collect();
    if !changed.is_empty() {
        return Err(CommitError::ChangedOnDisk(changed));
    }

    // Stage.
    let mut created_dirs: Vec<PathBuf> = Vec::new();
    let mut temps: Vec<(usize, PathBuf)> = Vec::new();
    let unstage = |created: &[PathBuf], temps: &[(usize, PathBuf)]| {
        for (_, t) in temps {
            let _ = fs::remove_file(t);
        }
        for d in created.iter().rev() {
            let _ = fs::remove_dir(d);
        }
    };
    for (i, w) in writes.iter().enumerate() {
        let Some(content) = &w.content else { continue };
        let io = |e| CommitError::Io {
            path: w.path.clone(),
            source: e,
        };
        if let Some(dir) = w.path.parent() {
            let mut missing = Vec::new();
            let mut d = Some(dir);
            while let Some(p) = d.filter(|p| !p.as_os_str().is_empty() && !p.exists()) {
                missing.push(p.to_path_buf());
                d = p.parent();
            }
            for m in missing.into_iter().rev() {
                if let Err(e) = fs::create_dir(&m) {
                    unstage(&created_dirs, &temps);
                    return Err(io(e));
                }
                created_dirs.push(m);
            }
        }
        let t = temp_of(&w.path);
        if let Err(e) = fs::write(&t, content) {
            unstage(&created_dirs, &temps);
            return Err(io(e));
        }
        temps.push((i, t));
    }

    // Commit, remembering how to undo each step.
    let mut done: Vec<(usize, Option<String>)> = Vec::new();
    let mut result: Result<(), CommitError> = Ok(());
    let mut staged = temps.iter();
    for (i, w) in writes.iter().enumerate() {
        let step = match &w.content {
            Some(_) => {
                let (_, t) = staged.next().expect("staged in order");
                fs::rename(t, &w.path)
            }
            None => fs::remove_file(&w.path),
        };
        match step {
            Ok(()) => done.push((i, w.expected.clone())),
            Err(e) => {
                result = Err(CommitError::Io {
                    path: w.path.clone(),
                    source: e,
                });
                break;
            }
        }
    }
    if let Err(e) = result {
        for (i, original) in done.into_iter().rev() {
            let path = &writes[i].path;
            match original {
                Some(text) => {
                    let _ = fs::write(path, text);
                }
                None => {
                    let _ = fs::remove_file(path);
                }
            }
        }
        unstage(&created_dirs, &temps);
        return Err(e);
    }
    Ok(writes.iter().map(|w| w.path.clone()).collect())
}

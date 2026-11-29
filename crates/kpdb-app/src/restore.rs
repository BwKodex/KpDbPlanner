//! Restore points (#48): before a Plan is applied, the files it may change
//! are copied into the app data directory (never into the Project, so the
//! Project stays diff-clean and the copy survives `git clean`).
//!
//! # What is snapshotted
//!
//! * every Project file as it is on disk: the manifest, Group files,
//!   Layouts, Baselines and sync files;
//! * for a sync, also each code file the sync reports it will change
//!   (Django `models.py`, EF `*.g.cs`), including ones outside the Project
//!   folder (`../backend/...` is stored under `__up__/backend/...`);
//! * files a Plan will create are listed as `absent` (nothing to copy).
//!
//! Layout: `<data>/restore/<project name>-<hash of its path>/<id>/` holds
//! `restore.json` and `files/<relative path>`. The newest [`KEEP`] points
//! per Project are kept.
//!
//! There is deliberately no in-app "restore" button: the user is told to
//! use git to revert ([`GIT_ADVICE`]); the copy is the safety net for
//! Projects that are not under version control, and for code files that
//! sync rewrote.

use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use serde::{Deserialize, Serialize};

/// How many restore points are kept per Project.
pub const KEEP: usize = 20;

pub const GIT_ADVICE: &str =
    "To undo this, revert the changes with git (for example `git restore .` or `git checkout -- .` in the Project folder). Projects not under git can copy the files back from the restore point.";

#[derive(Debug, Clone, PartialEq)]
pub struct RestorePoint {
    pub dir: PathBuf,
    /// Files copied, as paths relative to the Project folder.
    pub files: Vec<String>,
    /// Files that did not exist yet (nothing to copy).
    pub absent: Vec<String>,
    pub created_unix: u32,
    /// What to tell the user.
    pub message: String,
}

#[derive(Serialize, Deserialize)]
struct Record {
    label: String,
    project: String,
    created_unix: u32,
    files: Vec<String>,
    absent: Vec<String>,
}

static SEQ: AtomicU32 = AtomicU32::new(0);

fn project_key(project: &Path) -> String {
    let name = project
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "project".into());
    // FNV-1a of the full path: distinguishes two Projects with one name
    let mut h: u64 = 0xcbf29ce484222325;
    for b in project.to_string_lossy().bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x100000001b3);
    }
    let name: String = name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    format!("{name}-{h:08x}")
}

fn root_for(data: &Path, project: &Path) -> PathBuf {
    data.join("restore").join(project_key(project))
}

/// Where `rel` is stored under `files/`: `..` becomes `__up__`.
fn stored_path(rel: &str) -> std::io::Result<PathBuf> {
    let mut out = PathBuf::new();
    for c in Path::new(rel).components() {
        match c {
            Component::Normal(p) => out.push(p),
            Component::ParentDir => out.push("__up__"),
            Component::CurDir => {}
            _ => {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    format!("`{rel}` must be a relative path"),
                ))
            }
        }
    }
    Ok(out)
}

pub fn create(
    data: &Path,
    project: &Path,
    files: &[String],
    label: &str,
) -> std::io::Result<RestorePoint> {
    let created_unix = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as u32)
        .unwrap_or(0);
    let id = format!(
        "{created_unix:010}-{:04}",
        SEQ.fetch_add(1, Ordering::SeqCst) % 10_000
    );
    let dir = root_for(data, project).join(id);
    let mut copied = Vec::new();
    let mut absent = Vec::new();
    // validate every path before writing anything
    let targets: Vec<(String, PathBuf)> = files
        .iter()
        .map(|f| stored_path(f).map(|p| (f.clone(), dir.join("files").join(p))))
        .collect::<Result<_, _>>()?;
    std::fs::create_dir_all(dir.join("files"))?;
    for (rel, dest) in targets {
        let src = project.join(&rel);
        if src.is_file() {
            if let Some(parent) = dest.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::copy(&src, &dest)?;
            copied.push(rel);
        } else {
            absent.push(rel);
        }
    }
    let record = Record {
        label: label.into(),
        project: project.to_string_lossy().into_owned(),
        created_unix,
        files: copied.clone(),
        absent: absent.clone(),
    };
    std::fs::write(
        dir.join("restore.json"),
        serde_json::to_string_pretty(&record).map_err(std::io::Error::other)?,
    )?;
    prune(&root_for(data, project));
    let message = format!(
        "A restore point of {} file(s) was saved to {} before applying. {GIT_ADVICE}",
        copied.len(),
        dir.display()
    );
    Ok(RestorePoint {
        dir,
        files: copied,
        absent,
        created_unix,
        message,
    })
}

fn sorted_dirs(root: &Path) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(root)
        .map(|rd| {
            rd.filter_map(Result::ok)
                .map(|e| e.path())
                .filter(|p| p.join("restore.json").is_file())
                .collect()
        })
        .unwrap_or_default();
    dirs.sort();
    dirs.reverse();
    dirs
}

fn prune(root: &Path) {
    for old in sorted_dirs(root).into_iter().skip(KEEP) {
        let _ = std::fs::remove_dir_all(old);
    }
}

/// The restore points of `project`, newest first.
pub fn list(data: &Path, project: &Path) -> Vec<RestorePoint> {
    sorted_dirs(&root_for(data, project))
        .into_iter()
        .filter_map(|dir| {
            let r: Record =
                serde_json::from_str(&std::fs::read_to_string(dir.join("restore.json")).ok()?)
                    .ok()?;
            let message = format!(
                "Restore point `{}` at {}. {GIT_ADVICE}",
                r.label,
                dir.display()
            );
            Some(RestorePoint {
                dir,
                files: r.files,
                absent: r.absent,
                created_unix: r.created_unix,
                message,
            })
        })
        .collect()
}

//! Recovery snapshots (#32): a periodic copy of the unsaved edits, kept in
//! the app's data directory (never in the Project, which stays diff-clean),
//! offered for restore or discard after a crash.
//!
//! The shell calls [`AppCore::write_recovery_snapshot`] every few seconds and
//! [`AppCore::discard_recovery`] on a clean exit, so a snapshot that is still
//! there at the next start means the app did not shut down properly. One
//! snapshot per Project folder (the file name is a hash of the folder path).
//! It holds the unsaved files' texts plus what each file held on disk when
//! the edits began; restoring skips files that changed on disk since, so an
//! external edit is never overwritten by a restore.
//!
//! Codes (KP1570-KP1589): `KP1572` a snapshot could not be written,
//! `KP1573` there is no snapshot to restore, `KP1574` the restored files do
//! not form a loadable Project.

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use kpdb_core::command::UnsavedFile;
use serde::{Deserialize, Serialize};

use crate::core::{dto, error};
use crate::dto::*;
use crate::dto_external::*;
use crate::AppCore;

pub const SNAPSHOT_FAILED: &str = "KP1572";
pub const NO_SNAPSHOT: &str = "KP1573";
pub const RESTORE_FAILED: &str = "KP1574";

#[derive(Serialize, Deserialize)]
struct Snapshot {
    project: String,
    saved_at: f64,
    files: Vec<UnsavedFile>,
}

/// `<OS data dir>/KpDbPlanner/recovery`: `%LOCALAPPDATA%` on Windows,
/// `~/Library/Application Support` on macOS, `$XDG_DATA_HOME` or
/// `~/.local/share` elsewhere; a folder in the temp directory when no home
/// directory can be found.
pub fn default_dir() -> PathBuf {
    let base = if cfg!(windows) {
        std::env::var_os("LOCALAPPDATA").map(PathBuf::from)
    } else if cfg!(target_os = "macos") {
        std::env::var_os("HOME").map(|h| PathBuf::from(h).join("Library/Application Support"))
    } else {
        std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))
    };
    base.unwrap_or_else(std::env::temp_dir)
        .join("KpDbPlanner")
        .join("recovery")
}

/// Where the snapshots live.
pub struct RecoveryStore {
    dir: PathBuf,
}

/// FNV-1a: stable across runs and platforms (unlike `DefaultHasher`).
fn fnv(text: &str) -> u64 {
    text.bytes().fold(0xcbf29ce484222325, |h, b| {
        (h ^ b as u64).wrapping_mul(0x100000001b3)
    })
}

impl RecoveryStore {
    pub fn new(dir: PathBuf) -> RecoveryStore {
        RecoveryStore { dir }
    }

    fn file_for(&self, project: &Path) -> PathBuf {
        let key = project
            .canonicalize()
            .unwrap_or_else(|_| project.to_path_buf());
        self.dir
            .join(format!("{:016x}.json", fnv(&key.to_string_lossy())))
    }

    fn write(&self, project: &Path, files: Vec<UnsavedFile>) -> std::io::Result<()> {
        let snap = Snapshot {
            project: project.to_string_lossy().into_owned(),
            saved_at: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_secs_f64())
                .unwrap_or(0.0),
            files,
        };
        std::fs::create_dir_all(&self.dir)?;
        let path = self.file_for(project);
        let tmp = path.with_extension("json.tmp");
        std::fs::write(
            &tmp,
            serde_json::to_vec(&snap).map_err(std::io::Error::other)?,
        )?;
        std::fs::rename(&tmp, &path)
    }

    /// The snapshot of `project`; a damaged or foreign one reads as none.
    fn read(&self, project: &Path) -> Option<Snapshot> {
        let bytes = std::fs::read(self.file_for(project)).ok()?;
        serde_json::from_slice(&bytes).ok()
    }

    fn remove(&self, project: &Path) {
        let _ = std::fs::remove_file(self.file_for(project));
    }
}

impl AppCore {
    /// Snapshot the unsaved edits of the open Project. Returns whether a
    /// snapshot was written; with nothing unsaved the old snapshot is
    /// removed instead (returns false). Cheap when clean.
    pub fn write_recovery_snapshot(&self) -> Result<bool, CommandError> {
        let (dir, unsaved) = self.with(|s| (s.dir().to_path_buf(), s.unsaved()))?;
        let store = &self.extras.recovery;
        if unsaved.is_empty() {
            store.remove(&dir);
            return Ok(false);
        }
        store.write(&dir, unsaved).map_err(|e| {
            error(
                SNAPSHOT_FAILED,
                &format!("could not write a recovery snapshot: {e}"),
            )
        })?;
        Ok(true)
    }

    /// The snapshot left for the open Project by a session that did not end
    /// cleanly, if any. Ask right after opening.
    pub fn pending_recovery(&self) -> Result<Option<RecoveryOffer>, CommandError> {
        let dir = self.with(|s| s.dir().to_path_buf())?;
        let store = &self.extras.recovery;
        Ok(match store.read(&dir) {
            Some(s) if !s.files.is_empty() => Some(RecoveryOffer {
                saved_at: s.saved_at,
                files: s.files.into_iter().map(|f| f.path).collect(),
            }),
            Some(_) => None,
            None => {
                // unreadable or absent: a damaged snapshot must not nag forever
                store.remove(&dir);
                None
            }
        })
    }

    /// Put the snapshot's unsaved edits back. Files that changed on disk
    /// since the snapshot are skipped and listed.
    pub fn restore_recovery(&self) -> Result<RecoveryResult, CommandError> {
        let dir = self.with(|s| s.dir().to_path_buf())?;
        let snap = self.extras.recovery.read(&dir).ok_or_else(|| {
            error(
                NO_SNAPSHOT,
                "there is no recovery snapshot for this Project",
            )
        })?;
        let result = self.with(|s| {
            let r = s.restore_unsaved(&snap.files).map_err(|d| CommandError {
                diagnostics: std::iter::once(
                    error(RESTORE_FAILED, "the snapshot does not load")
                        .diagnostics
                        .remove(0),
                )
                .chain(d.iter().map(dto))
                .collect(),
            })?;
            Ok::<_, CommandError>(RecoveryResult {
                restored: r.restored,
                skipped: r.skipped,
                event: self.event(s, Vec::new(), true),
            })
        })??;
        // the restored edits are unsaved again: keep them covered
        let _ = self.write_recovery_snapshot();
        Ok(result)
    }

    /// Forget the open Project's snapshot (the user chose Discard, or the
    /// app is closing cleanly).
    pub fn discard_recovery(&self) -> Result<(), CommandError> {
        let dir = self.with(|s| s.dir().to_path_buf())?;
        self.extras.recovery.remove(&dir);
        Ok(())
    }
}

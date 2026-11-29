//! Payloads of external changes, degraded mode and recovery (#32). See
//! `external.rs` and `recovery.rs`. TypeScript is generated from these too.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::dto::{ChangeEvent, DiskChange};

/// `(file name, TypeScript source)` for every type here.
pub fn external_typescript_files() -> Vec<(String, String)> {
    let cfg = ts_rs::Config::new();
    macro_rules! files {
        ($($t:ty),* $(,)?) => {
            vec![$((
                format!("{}.ts", <$t as TS>::name(&cfg)),
                <$t as TS>::export_to_string(&cfg).expect("exportable"),
            )),*]
        };
    }
    files![
        ResolveChoice,
        FileResolution,
        WatchDegraded,
        RecoveryOffer,
        RecoveryResult
    ]
}

/// What to do with a file that changed on disk while there are unsaved edits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum ResolveChoice {
    /// Keep our version; the next save overwrites the disk version (this
    /// choice is the confirmation).
    Mine,
    /// Load the disk version; our edits to the file are dropped.
    Theirs,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct FileResolution {
    /// Project-relative path, as listed in `DiskChange.conflicts`.
    pub file: String,
    pub choice: ResolveChoice,
}

/// Event `watch-degraded`: the file watcher can no longer be trusted. The app
/// keeps working and checks the disk when the window gets focus (`check_disk`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
pub struct WatchDegraded {
    pub reason: String,
}

/// Unsaved edits of the open Project found in the app's data directory.
#[derive(Debug, Clone, Serialize, TS)]
pub struct RecoveryOffer {
    /// Seconds since the Unix epoch when the snapshot was taken.
    pub saved_at: f64,
    /// Project files holding unsaved edits in the snapshot.
    pub files: Vec<String>,
}

/// The outcome of restoring a snapshot.
#[derive(Debug, Clone, Serialize, TS)]
pub struct RecoveryResult {
    pub restored: Vec<String>,
    /// Not restored because they changed on disk after the snapshot.
    pub skipped: Vec<String>,
    pub event: ChangeEvent,
}

/// What a watcher event led to (see `AppCore::handle_watch_event`).
#[derive(Debug, Clone, Serialize)]
pub struct WatchOutcome {
    pub degraded: Option<WatchDegraded>,
    /// `None` when nothing relevant changed on disk.
    pub change: Option<DiskChange>,
}

//! The Project file watcher: tells the app when files under the Project
//! root change, so edits made by a program in the terminal (a coding agent
//! editing the TOML) show up without the user doing anything.
//!
//! This module is deliberately only the *detection* half. It knows nothing
//! about the Project or Tauri: it delivers [`WatchEvent`]s, debounced into
//! batches of Project-relative paths (always `/`-separated), ignoring
//! `.git`. What to do about a change is decided in
//! [`AppCore::handle_disk_change`](crate::AppCore::handle_disk_change)
//! (reload when clean, keep the user's edits when dirty); the shell then
//! emits the `files-changed` event and the usual `project-changed`.
//!
//! # Seam for #32 (external changes, degraded mode, recovery)
//!
//! * [`WatchEvent::Unreliable`] is delivered when the OS watcher reports an
//!   error (overflowed queue, removed root, no inotify watches left).
//!   Today the shell only forwards it; #32 should flip the app to its
//!   degraded mode there and fall back to checking `changed_on_disk` on
//!   window focus.
//! * `handle_disk_change` returns a [`DiskChange`](crate::DiskChange) saying
//!   what was found and whether the Project was reloaded; the dirty case
//!   (`reloaded == false`) is where #32 adds its conflict UI.
//! * Our own saves also fire events; they are harmless because the Session
//!   records what it wrote, so `changed_on_disk` is then empty.

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::mpsc::{channel, RecvTimeoutError};
use std::sync::Arc;
use std::time::Duration;

use notify::{EventKind, RecommendedWatcher, RecursiveMode, Watcher};

/// What the watcher tells its owner.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WatchEvent {
    /// These Project-relative paths were created, changed or removed.
    Changed(Vec<String>),
    /// Events may have been missed; treat everything as possibly changed.
    Unreliable(String),
}

pub type WatchSink = Arc<dyn Fn(WatchEvent) + Send + Sync>;

/// Watches one Project directory until dropped.
pub struct ProjectWatcher {
    _watcher: RecommendedWatcher,
}

/// `path` relative to `root` with `/` separators; `None` when it is outside
/// the root or inside `.git`.
fn relative(root: &Path, path: &Path) -> Option<String> {
    let rel = path.strip_prefix(root).ok()?;
    let parts: Vec<String> = rel
        .components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect();
    if parts.is_empty() || parts[0] == ".git" {
        return None;
    }
    Some(parts.join("/"))
}

impl ProjectWatcher {
    /// Start watching `dir` recursively. A burst of events is held until
    /// `debounce` passes with no new one, then delivered as one batch.
    pub fn start(dir: &Path, debounce: Duration, sink: WatchSink) -> notify::Result<Self> {
        // The OS reports resolved paths (macOS /var -> /private/var).
        let root = dir.canonicalize().unwrap_or_else(|_| dir.to_path_buf());
        let (tx, rx) = channel::<notify::Result<notify::Event>>();
        let mut watcher = notify::recommended_watcher(move |ev| {
            let _ = tx.send(ev);
        })?;
        watcher.watch(&root, RecursiveMode::Recursive)?;

        std::thread::spawn(move || {
            let mut pending: BTreeSet<String> = BTreeSet::new();
            let mut failure: Option<String> = None;
            loop {
                // Wait for the first event, or, with a batch open, for quiet.
                let next = if pending.is_empty() && failure.is_none() {
                    rx.recv().map_err(|_| RecvTimeoutError::Disconnected)
                } else {
                    rx.recv_timeout(debounce)
                };
                match next {
                    Ok(Ok(ev)) => {
                        if matches!(ev.kind, EventKind::Access(_)) {
                            continue;
                        }
                        pending.extend(ev.paths.iter().filter_map(|p| relative(&root, p)));
                    }
                    Ok(Err(e)) => failure = Some(e.to_string()),
                    Err(RecvTimeoutError::Timeout) => {
                        if let Some(reason) = failure.take() {
                            sink(WatchEvent::Unreliable(reason));
                        }
                        if !pending.is_empty() {
                            sink(WatchEvent::Changed(
                                std::mem::take(&mut pending).into_iter().collect(),
                            ));
                        }
                    }
                    Err(RecvTimeoutError::Disconnected) => break,
                }
            }
        });
        Ok(ProjectWatcher { _watcher: watcher })
    }
}

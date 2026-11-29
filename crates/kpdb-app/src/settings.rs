//! App settings: per-user preferences that belong to the machine, never to
//! a Project (so they never reach git). A small generic key/value store
//! kept as one JSON file in the app's config directory.
//!
//! Keys are dotted names, owned by the feature that uses them:
//!
//! * `autosave` (bool): save after every edit (#31).
//! * `terminal.presets` (array): terminal presets (#52 stores its here).
//!
//! The store is generic on purpose: a feature adds a key, not a new file.
//! Writes are atomic (temp file, then rename). A missing or corrupt file
//! reads as empty and is replaced on the next write.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

use serde_json::{Map, Value};

struct Inner {
    /// `None`: kept in memory only (tests, and before the shell has told us
    /// where the config directory is).
    path: Option<PathBuf>,
    values: Map<String, Value>,
}

pub struct AppSettings {
    inner: Mutex<Inner>,
}

fn read_values(path: &Path) -> Map<String, Value> {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|t| serde_json::from_str::<Map<String, Value>>(&t).ok())
        .unwrap_or_default()
}

impl AppSettings {
    pub fn in_memory() -> AppSettings {
        AppSettings {
            inner: Mutex::new(Inner {
                path: None,
                values: Map::new(),
            }),
        }
    }

    /// The store kept in the JSON file at `path` (created on first write).
    pub fn open(path: &Path) -> AppSettings {
        let s = AppSettings::in_memory();
        s.attach(path);
        s
    }

    /// Switch to the file at `path`, replacing what is held in memory by
    /// what the file holds. The Tauri shell calls this once at startup.
    pub fn attach(&self, path: &Path) {
        let mut inner = self.lock();
        inner.values = read_values(path);
        inner.path = Some(path.to_path_buf());
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|p| p.into_inner())
    }

    pub fn get(&self, key: &str) -> Option<Value> {
        self.lock().values.get(key).cloned()
    }

    /// Set `key` and write the file. On a write failure the in-memory value
    /// is still set, and the error says why it was not saved.
    pub fn set(&self, key: &str, value: Value) -> Result<(), String> {
        let mut inner = self.lock();
        inner.values.insert(key.to_string(), value);
        let Some(path) = &inner.path else {
            return Ok(());
        };
        let text = serde_json::to_string_pretty(&inner.values).map_err(|e| e.to_string())?;
        write_atomic(path, &text).map_err(|e| format!("cannot write {}: {e}", path.display()))
    }
}

fn write_atomic(path: &Path, text: &str) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, path)
}

//! App settings: a generic key/value store kept as one JSON file in the OS
//! config directory (never in a Project, so a Project stays portable and
//! diff-clean). Anything per-user and per-machine goes here: terminal
//! presets (#52), the autosave option (#31), and so on.
//!
//! API: [`Settings::open`] a file (or [`Settings::open_default`]), then
//! [`get`](Settings::get) / [`set`](Settings::set) / [`remove`](Settings::remove)
//! by key with any serde type. Each feature owns its keys; keep them
//! namespaced (`terminal.presets`). Writes are atomic (temp file, rename). A
//! missing or corrupt file reads as empty; the next `set` replaces it.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::{Map, Value};

pub struct Settings {
    path: PathBuf,
    values: Mutex<Map<String, Value>>,
}

/// `<OS config dir>/KpDbPlanner/settings.json`: `%APPDATA%` on Windows,
/// `~/Library/Application Support` on macOS, `$XDG_CONFIG_HOME` or
/// `~/.config` elsewhere. `None` when no home directory can be found.
pub fn default_path() -> Option<PathBuf> {
    let base = if cfg!(windows) {
        std::env::var_os("APPDATA").map(PathBuf::from)
    } else if cfg!(target_os = "macos") {
        std::env::var_os("HOME").map(|h| PathBuf::from(h).join("Library/Application Support"))
    } else {
        std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
    };
    base.map(|b| b.join("KpDbPlanner").join("settings.json"))
}

impl Settings {
    pub fn open(path: &Path) -> Settings {
        let values = std::fs::read_to_string(path)
            .ok()
            .and_then(|t| serde_json::from_str::<Value>(&t).ok())
            .and_then(|v| match v {
                Value::Object(m) => Some(m),
                _ => None,
            })
            .unwrap_or_default();
        Settings {
            path: path.to_path_buf(),
            values: Mutex::new(values),
        }
    }

    /// The store at [`default_path`]; without a home directory, a file in
    /// the temp directory (settings then do not outlive the machine's temp
    /// cleaning, which beats failing to start).
    pub fn open_default() -> Settings {
        Settings::open(
            &default_path().unwrap_or_else(|| std::env::temp_dir().join("kpdb-settings.json")),
        )
    }

    /// The file the settings are kept in.
    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn get<T: DeserializeOwned>(&self, key: &str) -> Option<T> {
        let values = self.values.lock().unwrap_or_else(|p| p.into_inner());
        values
            .get(key)
            .and_then(|v| serde_json::from_value(v.clone()).ok())
    }

    pub fn set<T: Serialize>(&self, key: &str, value: &T) -> std::io::Result<()> {
        let v = serde_json::to_value(value).map_err(std::io::Error::other)?;
        self.update(|m| {
            m.insert(key.to_string(), v);
        })
    }

    pub fn remove(&self, key: &str) -> std::io::Result<()> {
        self.update(|m| {
            m.remove(key);
        })
    }

    fn update(&self, f: impl FnOnce(&mut Map<String, Value>)) -> std::io::Result<()> {
        let mut values = self.values.lock().unwrap_or_else(|p| p.into_inner());
        let mut next = values.clone();
        f(&mut next);
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = self.path.with_extension("json.tmp");
        let text = serde_json::to_string_pretty(&Value::Object(next.clone()))
            .map_err(std::io::Error::other)?;
        std::fs::write(&tmp, text)?;
        std::fs::rename(&tmp, &self.path)?;
        *values = next;
        Ok(())
    }
}

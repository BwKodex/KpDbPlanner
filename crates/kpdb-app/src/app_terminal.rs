//! The AppCore commands added by the integrated terminal (#52): terminal
//! tabs, saved presets, and the file watcher with its disk-change handler.
//! Kept in its own file so parallel tickets editing `core.rs` do not collide.
//!
//! App-level codes (KP1550-KP1569): `KP1550` a terminal could not be
//! started, `KP1551` unknown terminal, `KP1552` app settings could not be
//! written, `KP1553` a preset needs a name and a command, `KP1554` the file
//! watcher could not start.

use std::sync::Mutex;
use std::time::Duration;

use kpdb_core::command::Session;

use crate::core::{dto, error};
use crate::dto::*;
use crate::settings::Settings;
use crate::terminal::{current_kpdb_dir, default_shell, TerminalSink, TerminalSpec, Terminals};
use crate::watcher::{ProjectWatcher, WatchSink};
use crate::AppCore;

pub const TERMINAL_FAILED: &str = "KP1550";
pub const NO_TERMINAL: &str = "KP1551";
pub const SETTINGS_FAILED: &str = "KP1552";
pub const BAD_PRESET: &str = "KP1553";
pub const WATCH_FAILED: &str = "KP1554";

/// The settings key holding the saved terminal presets (a JSON array of
/// [`TerminalPreset`]).
pub const PRESETS_KEY: &str = "terminal.presets";

/// How long the watcher waits for a burst of file events to end.
const WATCH_DEBOUNCE: Duration = Duration::from_millis(150);

/// State owned by the terminal feature, held inside [`AppCore`].
pub struct Extras {
    pub(crate) terminals: Terminals,
    pub(crate) settings: std::sync::Arc<Settings>,
    watcher: Mutex<Option<ProjectWatcher>>,
}

impl Extras {
    pub(crate) fn new(settings: Settings) -> Extras {
        Extras {
            terminals: Terminals::new(),
            settings: std::sync::Arc::new(settings),
            watcher: Mutex::new(None),
        }
    }
}

fn io_error(code: &str, what: &str, e: std::io::Error) -> CommandError {
    error(code, &format!("{what}: {e}"))
}

impl AppCore {
    /// The app settings store (shared with other features, e.g. autosave).
    pub fn settings(&self) -> &Settings {
        &self.extras.settings
    }

    /// Open a terminal tab in the Project root running the user's shell,
    /// with `kpdb` on `PATH` (when the CLI binary can be found, see
    /// [`current_kpdb_dir`]) and `KPDB_PROJECT` set to the Project folder.
    /// Output and exit arrive at `sink`.
    pub fn open_terminal(
        &self,
        rows: u16,
        cols: u16,
        sink: TerminalSink,
    ) -> Result<TerminalInfo, CommandError> {
        let cwd = self.with(|s| s.dir().to_path_buf())?;
        let shell = default_shell();
        let spec = TerminalSpec {
            env: vec![("KPDB_PROJECT".into(), cwd.to_string_lossy().into_owned())],
            cwd: cwd.clone(),
            shell: Some(shell.clone()),
            path_prepend: current_kpdb_dir(),
            rows,
            cols,
        };
        let id = self
            .extras
            .terminals
            .spawn(spec, sink)
            .map_err(|e| io_error(TERMINAL_FAILED, "could not start the shell", e))?;
        Ok(TerminalInfo {
            id,
            shell,
            cwd: cwd.to_string_lossy().into_owned(),
        })
    }

    /// Send keystrokes or pasted text to a terminal.
    pub fn terminal_write(&self, id: u32, data: &str) -> Result<(), CommandError> {
        self.extras
            .terminals
            .write(id, data.as_bytes())
            .map_err(|e| io_error(NO_TERMINAL, "terminal", e))
    }

    pub fn terminal_resize(&self, id: u32, rows: u16, cols: u16) -> Result<(), CommandError> {
        self.extras
            .terminals
            .resize(id, rows, cols)
            .map_err(|e| io_error(NO_TERMINAL, "terminal", e))
    }

    /// End a terminal's shell and forget the tab. Unknown ids are ignored.
    pub fn terminal_close(&self, id: u32) {
        self.extras.terminals.close(id);
    }

    /// The saved presets, in the order they were first saved.
    pub fn terminal_presets(&self) -> Result<Vec<TerminalPreset>, CommandError> {
        Ok(self.extras.settings.get(PRESETS_KEY).unwrap_or_default())
    }

    /// Add a preset, or replace the one with the same name. Stored in app
    /// settings only.
    pub fn save_terminal_preset(&self, preset: TerminalPreset) -> Result<(), CommandError> {
        if preset.name.trim().is_empty() || preset.command.trim().is_empty() {
            return Err(error(BAD_PRESET, "a preset needs a name and a command"));
        }
        let mut all = self.terminal_presets()?;
        match all.iter_mut().find(|p| p.name == preset.name) {
            Some(existing) => *existing = preset,
            None => all.push(preset),
        }
        self.extras
            .settings
            .set(PRESETS_KEY, &all)
            .map_err(|e| io_error(SETTINGS_FAILED, "could not save settings", e))
    }

    pub fn delete_terminal_preset(&self, name: &str) -> Result<(), CommandError> {
        let mut all = self.terminal_presets()?;
        all.retain(|p| p.name != name);
        self.extras
            .settings
            .set(PRESETS_KEY, &all)
            .map_err(|e| io_error(SETTINGS_FAILED, "could not save settings", e))
    }

    /// Watch the open Project's folder; `sink` hears every batch of changes
    /// (see [`crate::watcher`]). Replaces the watch of a previously open
    /// Project. Call [`handle_disk_change`](Self::handle_disk_change) when a
    /// batch arrives.
    pub fn watch_project(&self, sink: WatchSink) -> Result<(), CommandError> {
        let dir = self.with(|s| s.dir().to_path_buf())?;
        let watcher = ProjectWatcher::start(&dir, WATCH_DEBOUNCE, sink)
            .map_err(|e| error(WATCH_FAILED, &format!("could not watch the Project: {e}")))?;
        *self
            .extras
            .watcher
            .lock()
            .unwrap_or_else(|p| p.into_inner()) = Some(watcher);
        Ok(())
    }

    /// React to files having changed on disk. If any file really differs
    /// from what was loaded or last saved: a Project without unsaved edits
    /// is re-read (a `reset` event results); with unsaved edits nothing is
    /// loaded and the user's work stays (saving is still refused with
    /// `KP1502`, and #32 builds the resolution UI on this).
    pub fn handle_disk_change(&self) -> Result<DiskChange, CommandError> {
        self.with(|s: &mut Session| {
            let files = s.changed_on_disk();
            if files.is_empty() || s.is_dirty() {
                return Ok(DiskChange {
                    files,
                    reloaded: false,
                    event: None,
                });
            }
            s.reload().map_err(|d| CommandError {
                diagnostics: d.iter().map(dto).collect(),
            })?;
            Ok(DiskChange {
                files,
                reloaded: true,
                event: Some(self.event(s, Vec::new(), true)),
            })
        })?
    }
}

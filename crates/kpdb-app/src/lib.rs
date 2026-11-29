//! The app's command layer: everything the UI can ask of the Project, with
//! no dependency on Tauri so it is tested on every platform. The Tauri shell
//! (`shell` feature) only forwards IPC calls to [`AppCore`] and emits the
//! [`ChangeEvent`]s it returns. See ADR 0005.
//!
//! # The IPC protocol
//!
//! * The frontend never holds a model. It calls commands, and every edit
//!   returns a [`ChangeEvent`] that is also broadcast as the Tauri event
//!   `project-changed` (so other windows and panels hear it too). Events
//!   carry a growing `revision`; a receiver ignores one it has seen.
//! * `changed_ids` lists the Objects or Groups whose content changed. When
//!   `reset` is set (undo, redo, reload) the Ids are unknown: refetch
//!   everything that is on screen.
//! * Opening sends a [`ProjectSummary`] (Group tree, a header per Object).
//!   [`Scene`] (geometry for one Layout and theme) and [`ObjectDetails`] are
//!   fetched on demand and are caches to throw away on a change event.
//! * Call `scene` at most once per frame; it resolves the whole Layout.
//! * Refused commands reject with a [`CommandError`] holding Diagnostics.
//!   App-level codes (KP1500-KP1549): `KP1500` no Project open, `KP1501`
//!   unknown Object, `KP1502` save refused because files changed on disk.
//!   Editing (KP1530-KP1549): `KP1530` an edit's attribute or value is not
//!   understood (the command layer's own codes explain structural refusals).
//! * Terminal (KP1550-KP1569, see `app_terminal.rs`): `open_terminal`
//!   starts a shell tab in the Project root and returns its id; output and
//!   exit then arrive as the events `terminal-output` / `terminal-exit`
//!   (payloads [`TerminalOutput`], [`TerminalExit`]); input goes back with
//!   `terminal_write`, `terminal_resize`, `terminal_close`. Presets are app
//!   settings (`terminal_presets`, `save_terminal_preset`,
//!   `delete_terminal_preset`), never Project files. The shell watches the
//!   Project folder; real changes on disk emit `files-changed` ([`DiskChange`])
//!   and, if the Project was reloaded, `project-changed` with `reset`.
//! * Auto-arrange (KP1690-KP1709, see `arrange_ui.rs`): `arrange` takes an
//!   [`ArrangeRequest`] (whole Project or one Group's subtree, keep-existing
//!   or not) and resolves when done with an [`ArrangeOutcome`] (`applied`,
//!   `cancelled` or `stale`); meanwhile the event `arrange-progress`
//!   ([`ArrangeProgress`]) reports Groups done. `cancel_arrange` stops it.
//!   It runs off the Session lock, applies as one undo step, and discards its
//!   result when any Project file changed meanwhile. `KP1690` another run is
//!   active; `KP1691` the stale notice. Arranging a subtree keeps the
//!   Group's top-left but it can grow over siblings: the outcome lists them.
//! * Positions in `move_node` are relative to the parent Group (ADR 0006).
//!
//! The TypeScript types for every payload are generated from [`dto`]; see
//! `tests/generated_types.rs`.

mod app_terminal;
mod arrange_ui;
mod canvas;
pub mod canvas_dto;
mod core;
pub mod dto;
pub mod dto_edit;
mod edit;
pub mod settings;
pub mod terminal;
pub mod watcher;

#[cfg(feature = "shell")]
pub mod shell;

pub use crate::core::AppCore;
pub use arrange_ui::*;
pub use canvas_dto::*;
pub use dto::*;
pub use dto_edit::*;

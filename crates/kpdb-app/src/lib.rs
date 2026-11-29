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
//! * Positions in `move_node` are relative to the parent Group (ADR 0006).
//!
//! The TypeScript types for every payload are generated from [`dto`]; see
//! `tests/generated_types.rs`.

mod core;
pub mod dto;
pub mod dto_edit;
mod edit;
mod settings;

#[cfg(feature = "shell")]
pub mod shell;

pub use crate::core::AppCore;
pub use dto::*;
pub use dto_edit::*;
pub use settings::AppSettings;

//! The app's command layer: everything the UI can ask of the Project, with
//! no dependency on Tauri so it is tested on every platform. The Tauri shell
//! (`shell` feature) only forwards IPC calls to [`AppCore`] and emits the
//! [`ChangeEvent`]s it returns. See ADR 0005.

mod core;
pub mod dto;

#[cfg(feature = "shell")]
pub mod shell;

pub use crate::core::AppCore;
pub use dto::*;

//! KpDbPlanner core: the Project model, validation and the TOML store.
//! Depends only on `kpdb-arrange` among our crates and does no network or UI work.

pub mod auto_arrange;
pub mod baseline;
pub mod color;
pub mod command;
pub mod convert;
pub mod diagnostic;
pub mod eol;
pub mod export;
pub mod import;
mod index;
pub mod layout;
pub mod lifecycle;
pub mod merge;
pub mod migrate;
pub mod model;
pub mod names;
pub mod plan;
pub mod project;
pub mod schema;
pub mod skill;
pub mod split;
pub mod sync;
pub mod tool;
mod validate;
pub mod view;

pub use diagnostic::{Diagnostic, Severity};
pub use project::{open, open_source, Opened, Project};

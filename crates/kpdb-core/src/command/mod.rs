//! The typed command layer: every edit is a [`Command`] applied through a
//! [`Session`], which turns it into a format-preserving [`Patch`] of whole
//! files (edited with `toml_edit`, so comments and ordering survive), checks
//! the result, and keeps undo/redo stacks. The Project lives here, in the
//! Rust core (ADR 0005); a frontend only sends commands.
//!
//! A command is rejected, and nothing changes, when it would introduce a
//! structural error. Writing to disk is a separate, explicit step
//! ([`Session::save`]).

mod arrange;
mod edit;
mod field;
mod layout;
mod session;
mod table;

pub use arrange::{ArrangeLayout, ArrangedEntry};
pub use field::{AddField, DeleteField, EditField, FieldEdit};
pub use layout::{
    rebase_layouts, MoveIntoGroup, MoveNode, SetCollapsed, SetDefaultLayout, SetHidden,
};
pub use session::{
    Applied, FilePatch, IdReservations, NoReservations, Patch, Rejected, SaveError, Session, Tx,
};
pub use table::{AddTable, DeleteTable, EditTable, TableEdit};

/// Diagnostic codes of the command layer (KP0600-KP0699).
pub mod codes {
    /// A new Id matches an Id a Baseline or Layout still refers to (warning).
    pub const ID_STILL_REFERENCED: &str = "KP0600";
    /// A command names a Group, Table or Field that does not exist.
    pub const NOT_FOUND: &str = "KP0601";
    /// A command would create something that already exists.
    pub const ALREADY_EXISTS: &str = "KP0602";
    /// A file changed on disk since it was loaded; not overwritten.
    pub const CHANGED_ON_DISK: &str = "KP0603";
    /// A file could not be read or written.
    pub const IO: &str = "KP0604";
    /// The TOML is written in a form the editor does not handle.
    pub const UNSUPPORTED_SHAPE: &str = "KP0605";
}

/// One edit. `apply` edits documents through the [`Tx`] and returns the Ids
/// of the Objects it changed. It never touches the disk.
pub trait Command {
    fn apply(&self, tx: &mut Tx<'_>) -> Result<Vec<String>, crate::Diagnostic>;
}

/// A slug for an Id, derived from a db name or display name: lowercase
/// letters and digits, with `_` between runs of anything else.
pub fn slugify(text: &str) -> String {
    let mut out = String::new();
    let mut pending = false;
    for c in text.chars() {
        if c.is_ascii_alphanumeric() {
            if pending && !out.is_empty() {
                out.push('_');
            }
            pending = false;
            out.push(c.to_ascii_lowercase());
        } else {
            pending = true;
        }
    }
    if out.is_empty() {
        out.push_str("object");
    }
    out
}

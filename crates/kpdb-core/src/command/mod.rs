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
mod batch;
mod bulk;
mod chunks;
mod color;
mod constraint;
mod delete;
mod edit;
mod field;
mod foreign_key;
mod group;
mod layout;
mod move_object;
mod object;
mod session;
mod table;
mod tree;

pub use arrange::{ArrangeLayout, ArrangedEntry};
pub use batch::{AddPlaced, Batch};
pub use bulk::{BulkEditFields, BulkEditObjects};
pub use color::{SetGroupColor, SetLayoutColor, SetLayoutTextColor};
pub use constraint::{
    AddCheck, AddIndex, AddUnique, ConstraintKind, DeleteConstraint, SetPrimaryKey,
};
pub(crate) use delete::impact;
pub use delete::{BulkDeleteObjects, DeleteObject, Reference, ReferenceKind};
pub(crate) use edit::{diag, set_value, table_at_mut, unsupported};
pub use field::{AddField, DeleteField, EditField, FieldEdit};
pub use foreign_key::{AddForeignKey, EditForeignKey};
pub use group::{AddGroup, DeleteGroup, EditGroup, GroupContents, GroupEdit};
pub use layout::{
    rebase_layouts, rebase_layouts_many, MoveIntoGroup, MoveNode, SetCollapsed, SetDefaultLayout,
    SetHidden,
};
pub use move_object::{BulkMoveObjects, MoveObject};
pub(crate) use object::locate;
pub use object::{AddObject, DeleteEnumValue, EditObject, ObjectAttr, SetEnumValue};
pub use session::{
    Applied, FilePatch, IdReservations, NoReservations, Patch, Rejected, Restored, SaveError,
    Session, Tx, UnsavedFile,
};
pub use table::{AddTable, DeleteTable, EditTable, TableEdit};
pub(crate) use tree::{put_tree, take_tree};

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
    /// A delete was refused because references remain and removing them was
    /// not requested (KP0800-KP0849: constraints, Objects, Groups, bulk).
    pub const DELETE_BLOCKED: &str = "KP0800";
    /// The foreign-key helper cannot tell which Field a new column copies.
    pub const FK_HELPER_NO_TARGET: &str = "KP0801";
    /// The Id exists but names a different kind of Object than the command needs.
    pub const WRONG_KIND: &str = "KP0802";
    /// A Group cannot be moved or deleted this way.
    pub const GROUP_OPERATION: &str = "KP0803";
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

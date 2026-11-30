//! EF Core code import (ADR 0004): C# is read as a syntax tree with
//! tree-sitter and never executed. The reader turns entities, `DbContext`
//! fluent configuration and attributes into a [`SourceModel`] plus a report
//! of what it cannot map; the existing Plan engine does the rest. An opt-in
//! path ([`tools`]) imports the SQL script of the EF tools instead.
//!
//! Kept out of `kpdb-core` so the core stays free of the tree-sitter
//! dependency.

mod build;
mod source;
pub mod sync;
pub mod syntax;
pub mod tools;

pub use source::{plan_source, plan_source_with, KIND};

use kpdb_core::import::model::QualName;
use kpdb_core::import::ReadResult;

/// Diagnostic codes of EF import (KP1400-KP1449).
pub mod codes {
    /// A C# file has syntax errors; what could be read is used.
    pub const SYNTAX: &str = "KP1400";
    /// No entity types were found.
    pub const NO_ENTITIES: &str = "KP1401";
    /// Inheritance: the entity is unmapped and left alone.
    pub const INHERITANCE: &str = "KP1410";
    /// Owned or complex type: the property is unmapped.
    pub const OWNED: &str = "KP1411";
    /// Table splitting: the entities are unmapped.
    pub const TABLE_SPLITTING: &str = "KP1412";
    /// Another configuration the import does not read; ignored.
    pub const UNSUPPORTED: &str = "KP1413";
    /// A property type the model cannot express; the property is unmapped.
    pub const UNMAPPED_TYPE: &str = "KP1414";
    /// A navigation without a foreign key property (shadow property).
    pub const SHADOW_KEY: &str = "KP1415";
    /// Configuration names a property or entity the code does not define.
    pub const UNKNOWN_MEMBER: &str = "KP1420";
    /// An Object imported earlier is kept: the code now uses a construct
    /// the import cannot map.
    pub const KEPT_UNMAPPED: &str = "KP1416";
    /// The EF tools path needs explicit confirmation to run project code.
    pub const NOT_CONFIRMED: &str = "KP1440";
    /// Warning: the SQL came from running project code.
    pub const RAN_PROJECT_CODE: &str = "KP1441";
    /// The EF tools failed.
    pub const TOOLS_FAILED: &str = "KP1442";
}

/// One C# input file: its path (as shown in Diagnostics) and text.
#[derive(Debug, Clone)]
pub struct CsFile {
    pub path: String,
    pub text: String,
}

/// An Object whose Id a `kpdb:<id>` marker names.
#[derive(Debug, Clone, PartialEq)]
pub struct Marked {
    pub id: String,
    pub name: QualName,
    /// `table`, `view`, `enum` or `sequence`.
    pub kind: &'static str,
}

/// A column whose Field Id a `kpdb:<table>.<field>` marker names.
#[derive(Debug, Clone, PartialEq)]
pub struct MarkedField {
    pub table: QualName,
    /// The column's db name.
    pub column: String,
    pub id: String,
}

/// A foreign key whose Id a `kpdb:<table>.<fk>` marker names.
#[derive(Debug, Clone, PartialEq)]
pub struct MarkedKey {
    pub table: QualName,
    /// The db names of the key's columns.
    pub columns: Vec<String>,
    pub id: String,
}

/// What reading produced: the model and report, and the Ids markers name.
#[derive(Debug, Default)]
pub struct EfRead {
    pub read: ReadResult,
    pub marked: Vec<Marked>,
    pub fields: Vec<MarkedField>,
    pub keys: Vec<MarkedKey>,
    /// Names (as the database sees them) of entities left unmapped.
    pub unmapped: Vec<QualName>,
}

/// Read C# files into a [`ReadResult`] (markers are dropped; see
/// [`read_marked`]).
pub fn read(files: &[CsFile]) -> ReadResult {
    read_marked(files).read
}

/// Read C# files, keeping the Ids `kpdb:<id>` markers name.
pub fn read_marked(files: &[CsFile]) -> EfRead {
    build::build(files)
}

//! Importing a Source into a Plan. A dialect reader (one per Dialect and
//! kind of Source) produces a [`model::SourceModel`] plus Diagnostics; the
//! planner ([`crate::plan`]) turns that into a reviewable Plan. Keep the two
//! apart: readers know nothing of the Project, the planner nothing of SQL.

mod ddl;
pub mod live;
pub mod model;
pub mod mssql;
pub mod mysql;
pub mod postgres;
mod source;
pub mod sqlite;

pub use source::{plan_source, plan_source_with, reader_for, DdlReader};

/// Diagnostic codes of import (KP1100-KP1199).
pub mod codes {
    /// A SQL statement could not be parsed; it is skipped, the rest import.
    pub const PARSE_FAILED: &str = "KP1100";
    /// A statement parsed but the model cannot express it; listed, not imported.
    pub const NOT_IMPORTED: &str = "KP1101";
    /// A column type is not modelled; imported as a string with the native type.
    pub const UNKNOWN_TYPE: &str = "KP1102";
    /// A foreign key points at a table that is not imported; dropped.
    pub const FK_DROPPED: &str = "KP1103";
    /// The Source is unknown, misconfigured or unreadable.
    pub const BAD_SOURCE: &str = "KP1104";
    /// A statement names a table or column the files never define.
    pub const UNKNOWN_REFERENCE: &str = "KP1105";
    /// An Object of this Source is already in the Project; left untouched.
    pub const ALREADY_IMPORTED: &str = "KP1106";
    /// A Baseline file could not be read.
    pub const BAD_BASELINE: &str = "KP1107";
    /// A Plan could not be applied; nothing changed.
    pub const PLAN_REJECTED: &str = "KP1108";
}

/// Diagnostic codes of the MSSQL, MySQL/MariaDB and SQLite DDL readers
/// (KP1200-KP1249).
pub mod codes_ddl {
    /// A feature the model cannot express (partitioning, inheritance,
    /// storage options, engine-specific index types, triggers, procedures,
    /// permissions, ...); listed in the report, not imported.
    pub const UNMODELLED: &str = "KP1200";
    /// `sqlparser` cannot read this syntax; the reader rewrote the
    /// statement (or part of it) so the rest imports.
    pub const SYNTAX_REWRITTEN: &str = "KP1201";
}

/// Diagnostic codes of re-import and the merge (KP1300-KP1349).
pub mod merge_codes {
    /// The Source and the Project changed the same attribute (or one
    /// removed what the other changed); left alone until resolved.
    pub const CONFLICT: &str = "KP1300";
    /// A removed Object and a new one look like a rename.
    pub const RENAME_SUGGESTED: &str = "KP1301";
    /// A removal was held back: something in the Project still uses the Object.
    pub const REMOVAL_BLOCKED: &str = "KP1302";
    /// A renamed Object has unresolved conflicts and was left as it is.
    pub const HELD_BACK: &str = "KP1303";
    /// A rename or resolution named something the Plan does not contain.
    pub const BAD_DECISION: &str = "KP1304";
}

/// One input file of a DDL Source: its path (as shown in Diagnostics) and text.
#[derive(Debug, Clone)]
pub struct SqlFile {
    pub path: String,
    pub text: String,
}

/// What a dialect reader returns: the model, and a report. Statement
/// failures are Diagnostics here, never an `Err`: a reader always returns
/// whatever it could read.
#[derive(Debug, Default, Clone)]
pub struct ReadResult {
    pub model: model::SourceModel,
    pub diagnostics: Vec<crate::Diagnostic>,
}

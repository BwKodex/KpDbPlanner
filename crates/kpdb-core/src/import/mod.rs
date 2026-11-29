//! Importing a Source into a Plan. A dialect reader (one per Dialect and
//! kind of Source) produces a [`model::SourceModel`] plus Diagnostics; the
//! planner ([`crate::plan`]) turns that into a reviewable Plan. Keep the two
//! apart: readers know nothing of the Project, the planner nothing of SQL.

pub mod live;
pub mod model;
pub mod postgres;
mod source;

pub use source::{plan_source, reader_for, DdlReader};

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

/// One input file of a DDL Source: its path (as shown in Diagnostics) and text.
#[derive(Debug, Clone)]
pub struct SqlFile {
    pub path: String,
    pub text: String,
}

/// What a dialect reader returns: the model, and a report. Statement
/// failures are Diagnostics here, never an `Err`: a reader always returns
/// whatever it could read.
#[derive(Debug, Default)]
pub struct ReadResult {
    pub model: model::SourceModel,
    pub diagnostics: Vec<crate::Diagnostic>,
}

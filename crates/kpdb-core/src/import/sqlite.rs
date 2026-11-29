//! SQLite DDL reader (placeholder; filled in by its own tests).
use super::{ReadResult, SqlFile};

pub const DIALECT: &str = "sqlite";

pub fn read(_files: &[SqlFile]) -> ReadResult {
    ReadResult::default()
}

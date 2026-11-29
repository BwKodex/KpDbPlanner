//! MSSQL DDL reader (placeholder; filled in by its own tests).
use super::{ReadResult, SqlFile};

pub const DIALECT: &str = "mssql";

pub fn read(_files: &[SqlFile]) -> ReadResult {
    ReadResult::default()
}

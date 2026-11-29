//! The opt-in path: run the project's own `manage.py sqlmigrate`. This
//! executes project code; nothing here runs unless the caller passes a
//! confirmed [`SqlMigrate`].

use std::path::Path;

use kpdb_core::import::SqlFile;
use kpdb_core::Diagnostic;

use crate::plan::{error, SqlMigrate};

pub fn run(_root: &Path, _opts: &SqlMigrate) -> Result<Vec<SqlFile>, Vec<Diagnostic>> {
    Err(error(
        crate::codes::SQLMIGRATE_FAILED,
        "not implemented".into(),
    ))
}

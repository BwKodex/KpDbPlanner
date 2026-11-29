//! Django code import: static syntax-tree parsing of `models.py` files
//! (tree-sitter), never running project code (ADR 0004). Produces a
//! [`SourceModel`] for the Plan engine plus a report of everything it could
//! not map.

mod models;
mod pyast;

use std::collections::BTreeMap;

use kpdb_core::import::model::*;
use kpdb_core::Diagnostic;

/// Diagnostic codes of Django import (KP1350-KP1399).
pub mod codes {
    /// A Python file has syntax errors; models near them may be missing.
    pub const BAD_PYTHON: &str = "KP1350";
    /// A construct has no mapping; listed, never altered.
    pub const UNMAPPED: &str = "KP1351";
    /// A relation points at a model that is not imported; the FK is dropped.
    pub const UNRESOLVED_RELATION: &str = "KP1352";
    /// A `kpdb:<id>` marker is not a valid Id; ignored.
    pub const BAD_MARKER: &str = "KP1353";
    /// The opt-in `sqlmigrate` path failed.
    pub const SQLMIGRATE_FAILED: &str = "KP1354";
    /// No Django models were found at the Source's path.
    pub const NO_MODELS: &str = "KP1355";
}

/// One Python file to read: its path as shown in Diagnostics, and its text.
#[derive(Debug, Clone)]
pub struct PyFile {
    pub path: String,
    pub text: String,
}

/// What reading Django code yields.
#[derive(Debug, Default)]
pub struct DjangoRead {
    pub model: SourceModel,
    /// The report: unmapped constructs, unresolved references.
    pub diagnostics: Vec<Diagnostic>,
    /// Ids carried by `# kpdb:<id>` markers, by table name.
    pub marker_ids: BTreeMap<QualName, String>,
}

/// Read the models of `files`.
pub fn read(files: &[PyFile]) -> DjangoRead {
    let mut out = DjangoRead::default();
    let mut all = Vec::new();
    for f in files {
        let (models, mut d) = models::walk(f);
        all.extend(models);
        out.diagnostics.append(&mut d);
    }
    for m in all {
        let mut t = SourceTable::default();
        for c in m.cols {
            t.columns.insert(c.name, c.column);
        }
        t.primary_key = m.primary_key;
        out.model.objects.push(SourceObject {
            name: QualName::new(None, &m.table),
            comment: None,
            body: ObjectBody::Table(t),
        });
    }
    out
}

#![allow(dead_code)]
pub mod equiv;
pub mod mssql;
pub mod mysql;
pub mod pg;

use std::path::{Path, PathBuf};

use kpdb_core::import::model::*;
use kpdb_core::import::ReadResult;
use kpdb_introspect::{CancelToken, CatalogReader, Control, IntrospectError, ReadOptions};

pub fn fixture(rel: &str) -> String {
    let p = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(rel);
    std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))
}

/// A SQLite database file built from `sql`, inside `dir`.
pub fn sqlite_db(dir: &Path, sql: &str) -> PathBuf {
    let path = dir.join("test.db");
    let c = rusqlite::Connection::open(&path).unwrap();
    c.execute_batch(sql).unwrap();
    path
}

/// Read with default options, ignoring progress.
pub fn read_all(r: &mut dyn CatalogReader) -> ReadResult {
    read_with(r, &ReadOptions::default()).unwrap()
}

pub fn read_with(
    r: &mut dyn CatalogReader,
    opts: &ReadOptions,
) -> Result<ReadResult, IntrospectError> {
    let cancel = CancelToken::new();
    let mut ignore = |_: &kpdb_introspect::Progress| {};
    let mut ctl = Control {
        cancel: &cancel,
        progress: &mut ignore,
    };
    r.read(opts, &mut ctl)
}

pub fn table<'a>(r: &'a ReadResult, name: &str) -> &'a SourceTable {
    match &obj(r, name).body {
        ObjectBody::Table(t) => t,
        b => panic!("not a table: {b:?}"),
    }
}

pub fn obj<'a>(r: &'a ReadResult, name: &str) -> &'a SourceObject {
    r.model
        .objects
        .iter()
        .find(|o| o.name.name == name)
        .unwrap_or_else(|| panic!("no object {name}"))
}

/// SQL creating `n` small tables `t0000 .. tNNNN` (each references the
/// one before it), plus a view over the first two: a synthetic big database.
pub fn synthetic_sqlite_sql(n: usize) -> String {
    let mut sql = String::from("BEGIN;\n");
    for i in 0..n {
        let fk = if i > 0 {
            format!(", prev_id INTEGER REFERENCES t{:04} (id)", i - 1)
        } else {
            String::new()
        };
        sql.push_str(&format!(
            "CREATE TABLE t{i:04} (id INTEGER PRIMARY KEY, name VARCHAR(40) NOT NULL, note TEXT{fk});\n"
        ));
    }
    sql.push_str("CREATE VIEW v_first AS SELECT a.id FROM t0000 a JOIN t0001 b ON b.prev_id = a.id;\nCOMMIT;\n");
    sql
}

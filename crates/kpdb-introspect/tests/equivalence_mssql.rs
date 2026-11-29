//! Acceptance: importing a live SQL Server gives the same Project as
//! importing the equivalent DDL (the #40 golden `import-mssql-basic`).
//!
//! The fixture is run on the server as it is, except for the statements the
//! test server cannot take (`USE`, `CREATE USER`, `GRANT`: the database is a
//! throwaway one, and there is no `reporter` login).
mod common;

use common::equiv::*;
use common::mssql::TestDb;
use common::*;
use kpdb_introspect::mssql_reader::MssqlReader;
use serde_json::{Map, Value};

fn scrub(_: &mut Map<String, Value>) {}

#[test]
#[ignore = "needs KPDB_TEST_MSSQL_URL"]
fn live_mssql_gives_the_same_project_as_the_ddl_fixture() {
    let ddl = golden_sql("import-mssql-basic");
    let db = TestDb::with_fixture(&ddl);
    let read = read_all(&mut MssqlReader::connect(&db.url).unwrap());
    let (want, got) = both("mssql", &ddl, read, &scrub);
    assert_same(&want, &got);
}

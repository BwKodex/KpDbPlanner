//! Acceptance: importing a live MySQL gives the same Project as importing
//! the equivalent DDL (the #40 golden `import-mysql-basic`).
//!
//! Normalised away, because the database does not keep what the DDL said:
//! * the fixture's `PARTITION BY HASH` on `order` is left out of the live
//!   database, because a real server refuses partitioned tables with
//!   foreign keys (error 1506); partitioning is tested on its own;
//!
//! Nothing else is normalised: view definitions match too, because the
//! reader parses the server's text with the DDL reader's rules and drops the
//! database qualifier the server adds.
mod common;

use common::equiv::*;
use common::mysql::{Server, TestDb};
use common::*;
use kpdb_introspect::mysql_reader::MysqlReader;
use serde_json::{Map, Value};

fn scrub(_: &mut Map<String, Value>) {}

#[test]
#[ignore = "needs KPDB_TEST_MYSQL_URL"]
fn live_mysql_gives_the_same_project_as_the_ddl_fixture() {
    let ddl = golden_sql("import-mysql-basic");
    let live_sql = ddl.replace("\nPARTITION BY HASH (`id`) PARTITIONS 4", "");
    assert_ne!(live_sql, ddl);
    let db = TestDb::with(Server::Mysql, &live_sql);
    let read = read_all(&mut MysqlReader::connect(&db.url).unwrap());
    let (want, got) = both("mysql", &ddl, read, &scrub);
    assert_same(&want, &got);
}

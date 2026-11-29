//! Acceptance: importing a live MariaDB gives the same Project as importing
//! the equivalent DDL (the #40 golden `import-mariadb-gaps`).
//!
//! The fixture is a list of things the DDL reader cannot parse (system
//! versioning, application-time periods, `PERSISTENT` columns, Aria table
//! options); the DDL import skips those statements. The live import reads
//! them fine, so the comparison is over the objects the DDL import has
//! (`account`, `plain`, `invoice_seq`): the others are excluded from the
//! live read, and tested on their own in `mariadb.rs`.
//!
//! Normalised away:
//! * a sequence's `min_value` of 1: the fixture writes `MINVALUE 1`, which
//!   is MariaDB's default, and the catalog cannot say it was written, so the
//!   reader leaves a default bound unset (the DDL reader keeps what it is
//!   given).
mod common;

use common::equiv::*;
use common::mysql::{Server, TestDb};
use common::*;
use kpdb_introspect::mysql_reader::MysqlReader;
use kpdb_introspect::ReadOptions;
use serde_json::{Map, Value};

fn scrub(m: &mut Map<String, Value>) {
    if m.get("kind") == Some(&Value::String("sequence".into()))
        && matches!(
            m.get("min_value"),
            Some(Value::Null) | Some(Value::Number(_))
        )
        && m.get("min_value")
            .is_none_or(|v| v.is_null() || *v == Value::from(1))
    {
        m.remove("min_value");
    }
}

#[test]
#[ignore = "needs KPDB_TEST_MARIADB_URL"]
fn live_mariadb_gives_the_same_project_as_the_ddl_fixture() {
    let ddl = golden_sql("import-mariadb-gaps");
    let db = TestDb::with(Server::Mariadb, &ddl);
    let mut reader = MysqlReader::connect(&db.url).unwrap();
    let opts = ReadOptions {
        exclude: ["audit", "price", "slot", "product"]
            .map(String::from)
            .to_vec(),
        ..Default::default()
    };
    let read = read_with(&mut reader, &opts).unwrap();
    let (want, got) = both("mariadb", &ddl, read, &scrub);
    assert_same(&want, &got);
}

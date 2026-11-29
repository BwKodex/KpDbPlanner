//! Where MySQL's catalog differs from MariaDB's (see `mariadb.rs`), against
//! a real MySQL (set KPDB_TEST_MYSQL_URL).
mod common;

use common::mysql::{Server, TestDb};
use common::*;
use kpdb_core::import::model::*;
use kpdb_introspect::mysql_reader::MysqlReader;

#[test]
#[ignore = "needs KPDB_TEST_MYSQL_URL"]
fn mysql_reports_no_action_for_no_clause_and_keeps_an_explicit_restrict() {
    let db = TestDb::with(
        Server::Mysql,
        "CREATE TABLE p (id int PRIMARY KEY);
         CREATE TABLE c (id int PRIMARY KEY, a int, b int,
           CONSTRAINT fk_plain FOREIGN KEY (a) REFERENCES p (id),
           CONSTRAINT fk_restrict FOREIGN KEY (b) REFERENCES p (id) ON DELETE RESTRICT ON UPDATE SET NULL,
           CHECK (id > 0))",
    );
    let r = read_all(&mut MysqlReader::connect(&db.url).unwrap());
    let t = table(&r, "c");
    let by = |n: &str| {
        t.foreign_keys
            .iter()
            .find(|f| f.name.as_deref() == Some(n))
            .unwrap()
    };
    assert_eq!(
        (
            by("fk_plain").on_delete.clone(),
            by("fk_plain").on_update.clone()
        ),
        (None, None)
    );
    assert_eq!(by("fk_restrict").on_delete.as_deref(), Some("restrict"));
    assert_eq!(by("fk_restrict").on_update.as_deref(), Some("set_null"));
    // the foreign keys' own indexes are not listed as indexes
    assert!(t.indexes.is_empty(), "{:?}", t.indexes);
    // the `c_chk_1` name MySQL gave the check is not kept
    assert_eq!(t.checks.len(), 1);
    assert_eq!(t.checks[0].name, None);
}

#[test]
#[ignore = "needs KPDB_TEST_MYSQL_URL"]
fn mysql_keeps_json_as_json_and_reads_expression_defaults_and_enums() {
    let db = TestDb::with(
        Server::Mysql,
        "CREATE TABLE t (id int PRIMARY KEY, body json, u char(36) DEFAULT (uuid()),
           e enum('a','it''s','c') NOT NULL, tags set('x','y'))",
    );
    let r = read_all(&mut MysqlReader::connect(&db.url).unwrap());
    let t = table(&r, "t");
    assert_eq!(t.columns["body"].ty, "json");
    assert!(matches!(
        t.columns["u"].default,
        Some(SourceDefault::Expression { .. })
    ));
    assert_eq!(t.columns["e"].ty, "enum");
    match &obj(&r, "t_e").body {
        ObjectBody::Enum { values } => assert_eq!(values, &["a", "it's", "c"]),
        b => panic!("{b:?}"),
    }
    // SET is not modelled
    assert!(r
        .diagnostics
        .iter()
        .any(|d| d.code == "KP1102" && d.id_path.as_deref() == Some("t.tags")));
}

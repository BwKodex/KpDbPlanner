//! What MariaDB's catalog says differently from MySQL's, against a real
//! MariaDB (set KPDB_TEST_MARIADB_URL).
mod common;

use common::mysql::{Server, TestDb};
use common::*;
use kpdb_core::import::model::*;
use kpdb_introspect::mysql_reader::{Flavour, MysqlReader};
use kpdb_introspect::CatalogReader;

fn reader(db: &TestDb) -> MysqlReader {
    MysqlReader::connect(&db.url).unwrap()
}

#[test]
#[ignore = "needs KPDB_TEST_MARIADB_URL"]
fn the_server_is_recognised_as_mariadb() {
    let db = TestDb::new(Server::Mariadb);
    let r = reader(&db);
    assert_eq!(r.flavour(), Flavour::Mariadb);
    assert_eq!(r.dialect(), "mariadb");
}

#[test]
#[ignore = "needs KPDB_TEST_MARIADB_URL"]
fn a_foreign_key_without_an_action_is_not_reported_as_restrict() {
    // MariaDB reports RESTRICT for both no clause and an explicit RESTRICT
    // (MySQL: NO ACTION for no clause, RESTRICT only when written)
    let db = TestDb::with(
        Server::Mariadb,
        "CREATE TABLE p (id int PRIMARY KEY);
         CREATE TABLE c (id int PRIMARY KEY, a int, b int, d int,
           CONSTRAINT fk_plain FOREIGN KEY (a) REFERENCES p (id),
           CONSTRAINT fk_restrict FOREIGN KEY (b) REFERENCES p (id) ON DELETE RESTRICT,
           CONSTRAINT fk_null FOREIGN KEY (d) REFERENCES p (id) ON DELETE SET NULL ON UPDATE CASCADE)",
    );
    let r = read_all(&mut reader(&db));
    let fks = &table(&r, "c").foreign_keys;
    let by = |n: &str| fks.iter().find(|f| f.name.as_deref() == Some(n)).unwrap();
    assert_eq!(
        (
            by("fk_plain").on_delete.clone(),
            by("fk_plain").on_update.clone()
        ),
        (None, None)
    );
    assert_eq!(by("fk_restrict").on_delete, None);
    assert_eq!(by("fk_null").on_delete.as_deref(), Some("set_null"));
    assert_eq!(by("fk_null").on_update.as_deref(), Some("cascade"));
}

#[test]
#[ignore = "needs KPDB_TEST_MARIADB_URL"]
fn json_is_longtext_with_a_check_in_mariadb_and_reads_back_as_that() {
    // MariaDB's JSON is an alias for LONGTEXT with a json_valid check (and
    // the utf8mb4_bin collation); the catalog cannot tell it from a column
    // declared that way by hand, and the DDL fixture (#40) declares one by
    // hand and expects a string. So a `json` column reads as its stored
    // form: a string, with the check kept.
    let db = TestDb::with(
        Server::Mariadb,
        "CREATE TABLE doc (id int PRIMARY KEY, body json NOT NULL, CHECK (id > 0))",
    );
    let r = read_all(&mut reader(&db));
    let t = table(&r, "doc");
    assert_eq!(t.columns["body"].ty, "string");
    assert_eq!(
        t.columns["body"].native.as_deref(),
        Some("longtext COLLATE utf8mb4_bin")
    );
    let mut checks: Vec<(Option<&str>, &str)> = t
        .checks
        .iter()
        .map(|c| (c.name.as_deref(), c.expression.as_str()))
        .collect();
    checks.sort();
    // both unnamed: the generated names are not kept
    assert_eq!(checks.len(), 2, "{checks:?}");
    assert!(checks.iter().all(|(n, _)| n.is_none()), "{checks:?}");
    assert!(checks.iter().any(|(_, e)| *e == "json_valid(`body`)"));
}

#[test]
#[ignore = "needs KPDB_TEST_MARIADB_URL"]
fn defaults_are_sql_text_in_mariadb() {
    let db = TestDb::with(
        Server::Mariadb,
        "CREATE TABLE d (id int PRIMARY KEY,
           a varchar(10) DEFAULT NULL, b varchar(10) DEFAULT 'it''s', c int DEFAULT 5,
           e decimal(5,2) NOT NULL DEFAULT 1.50, f datetime DEFAULT current_timestamp(),
           g tinyint(1) NOT NULL DEFAULT 1, h varchar(10) DEFAULT 'NULL', i int)",
    );
    let r = read_all(&mut reader(&db));
    let c = &table(&r, "d").columns;
    assert_eq!(c["a"].default, None);
    assert_eq!(c["i"].default, None);
    assert_eq!(
        c["b"].default,
        Some(SourceDefault::Str {
            value: "it's".into()
        })
    );
    assert_eq!(c["c"].default, Some(SourceDefault::Int { value: 5 }));
    assert_eq!(c["e"].default, Some(SourceDefault::Float { value: 1.5 }));
    assert_eq!(c["g"].default, Some(SourceDefault::Bool { value: true }));
    // the text "NULL" is not the same as no default
    assert_eq!(
        c["h"].default,
        Some(SourceDefault::Str {
            value: "NULL".into()
        })
    );
    assert!(matches!(
        c["f"].default,
        Some(SourceDefault::Expression { .. })
    ));
}

#[test]
#[ignore = "needs KPDB_TEST_MARIADB_URL"]
fn sequences_are_tables_in_the_catalog_and_read_as_sequences() {
    let db = TestDb::with(
        Server::Mariadb,
        "CREATE SEQUENCE plain_seq;
         CREATE SEQUENCE down_seq START WITH 100 INCREMENT BY -5 MINVALUE -1000 MAXVALUE 100 NOCYCLE;
         CREATE SEQUENCE loop_seq START WITH 1 MAXVALUE 3 CYCLE;
         CREATE TABLE t (id bigint PRIMARY KEY DEFAULT NEXTVAL(plain_seq))",
    );
    let r = read_all(&mut reader(&db));
    let seq = |n: &str| match &obj(&r, n).body {
        ObjectBody::Sequence {
            start,
            increment,
            min_value,
            max_value,
            cycle,
        } => (*start, *increment, *min_value, *max_value, *cycle),
        b => panic!("{b:?}"),
    };
    assert_eq!(seq("plain_seq"), (Some(1), Some(1), None, None, None));
    assert_eq!(
        seq("down_seq"),
        (Some(100), Some(-5), Some(-1000), Some(100), None)
    );
    assert_eq!(
        seq("loop_seq"),
        (Some(1), Some(1), None, Some(3), Some(true))
    );
    assert_eq!(
        table(&r, "t").columns["id"].default,
        Some(SourceDefault::Sequence {
            name: QualName::new(None, "plain_seq")
        })
    );
    // a sequence is not also listed as a table
    assert_eq!(
        r.model
            .objects
            .iter()
            .filter(|o| o.name.name == "plain_seq")
            .count(),
        1
    );
}

#[test]
#[ignore = "needs KPDB_TEST_MARIADB_URL"]
fn what_the_ddl_reader_cannot_parse_imports_live_with_a_report() {
    let db = TestDb::with(
        Server::Mariadb,
        "CREATE TABLE audit (id int) ENGINE=Aria TRANSACTIONAL=1 PAGE_CHECKSUM=1;
         CREATE TABLE price (id int, amount decimal(10,2)) WITH SYSTEM VERSIONING;
         CREATE TABLE slot (id int, starts date NOT NULL, ends date NOT NULL, PERIOD FOR booked (starts, ends));
         CREATE TABLE product (id int PRIMARY KEY, price int NOT NULL,
           double_price int AS (price * 2) PERSISTENT, virt int AS (price + 1) VIRTUAL);",
    );
    let r = read_all(&mut reader(&db));
    for n in ["audit", "price", "slot", "product"] {
        table(&r, n);
    }
    let notes: Vec<(&str, Option<&str>)> = r
        .diagnostics
        .iter()
        .map(|d| (d.code, d.id_path.as_deref()))
        .collect();
    for want in [
        ("KP1253", Some("price")),
        ("KP1253", Some("product.double_price")),
        ("KP1253", Some("product.virt")),
    ] {
        assert!(notes.contains(&want), "{want:?} in {notes:?}");
    }
    let p = table(&r, "product");
    assert!(p.columns["double_price"]
        .native
        .as_deref()
        .unwrap()
        .contains("STORED"));
    assert!(p.columns["virt"]
        .native
        .as_deref()
        .unwrap()
        .contains("VIRTUAL"));
}

#[test]
#[ignore = "needs KPDB_TEST_MARIADB_URL"]
fn mariadb_only_types_and_on_update() {
    let db = TestDb::with(
        Server::Mariadb,
        "CREATE TABLE ty (id int(11) NOT NULL, u uuid, ip inet6, big bigint(20) unsigned,
           ts timestamp NOT NULL DEFAULT current_timestamp() ON UPDATE current_timestamp())",
    );
    let r = read_all(&mut reader(&db));
    let c = &table(&r, "ty").columns;
    assert_eq!(
        (c["id"].ty.as_str(), c["id"].bits, c["id"].native.clone()),
        ("integer", Some(32), None)
    );
    assert_eq!(c["u"].ty, "uuid");
    assert_eq!(
        (c["ip"].ty.as_str(), c["ip"].native.as_deref()),
        ("string", Some("inet6"))
    );
    assert_eq!(c["big"].native.as_deref(), Some("bigint(20) unsigned"));
    assert_eq!(
        c["ts"].native.as_deref(),
        Some("timestamp ON UPDATE CURRENT_TIMESTAMP")
    );
    assert!(r.diagnostics.iter().any(|d| d.code == "KP1102"));
}

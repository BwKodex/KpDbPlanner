//! More of the MySQL reader against a real MySQL (set KPDB_TEST_MYSQL_URL):
//! read-only behaviour, filters, batches, cancellation, unmodelled features.
mod common;

use common::mysql::{Server, TestDb};
use common::*;
use kpdb_introspect::mysql_reader::MysqlReader;
use kpdb_introspect::{
    CancelToken, CatalogReader, Control, IntrospectError, Progress, ReadOptions,
};

#[test]
#[ignore = "needs KPDB_TEST_MYSQL_URL"]
fn the_session_is_read_only_and_the_server_refuses_a_write() {
    let db = TestDb::with(
        Server::Mysql,
        "CREATE TABLE t (id int PRIMARY KEY); INSERT INTO t VALUES (1)",
    );
    let mut reader = MysqlReader::connect(&db.url).unwrap();
    read_all(&mut reader);
    // past the guard, straight on the connection
    let e = reader
        .try_write_for_test("INSERT INTO t VALUES (2)")
        .expect_err("the write was accepted");
    assert!(e.to_string().to_lowercase().contains("read"), "{e}");
}

#[test]
#[ignore = "needs KPDB_TEST_MYSQL_URL"]
fn filters_batches_and_unmodelled_features_are_applied_and_reported() {
    let db = TestDb::with(
        Server::Mysql,
        "CREATE TABLE person (
           id int PRIMARY KEY, geo geometry NOT NULL SRID 0, bio text, name varchar(50),
           gen int GENERATED ALWAYS AS (id * 2) STORED,
           FULLTEXT KEY ft_bio (bio), KEY ix_name_prefix (name(5)), KEY ix_name (name),
           SPATIAL KEY sp_geo (geo)
         );
         CREATE TABLE audit_a (id int);
         CREATE TABLE audit_b (id int);
         CREATE TABLE logs (id int, d date) PARTITION BY HASH (id) PARTITIONS 3;",
    );
    let opts = ReadOptions {
        exclude: vec!["audit_*".into()],
        batch_size: 1,
        ..Default::default()
    };
    let mut progress = Vec::new();
    let cancel = CancelToken::new();
    let mut record = |p: &Progress| progress.push(p.clone());
    let mut ctl = Control {
        cancel: &cancel,
        progress: &mut record,
    };
    let r = MysqlReader::connect(&db.url)
        .unwrap()
        .read(&opts, &mut ctl)
        .unwrap();
    let names: Vec<&str> = r
        .model
        .objects
        .iter()
        .map(|o| o.name.name.as_str())
        .collect();
    assert_eq!(names, ["logs", "person"]);
    assert_eq!(progress.first(), Some(&Progress::Listed { total: 2 }));
    assert_eq!(
        progress.last(),
        Some(&Progress::Reading { done: 2, total: 2 })
    );
    let notes: Vec<(&str, Option<&str>)> = r
        .diagnostics
        .iter()
        .map(|d| (d.code, d.id_path.as_deref()))
        .collect();
    for want in [
        ("KP1253", Some("person.gen")),
        ("KP1253", Some("person")),
        ("KP1253", Some("logs")),
        ("KP1102", Some("person.geo")),
    ] {
        assert!(notes.contains(&want), "{want:?} in {notes:?}");
    }
    let messages: String = r.diagnostics.iter().map(|d| d.message.clone()).collect();
    for what in ["FULLTEXT", "SPATIAL", "ix_name_prefix", "partitioning"] {
        assert!(messages.contains(what), "{what} in {messages}");
    }
    let t = table(&r, "person");
    assert_eq!(t.indexes.len(), 1);
    assert_eq!(t.indexes[0].name.as_deref(), Some("ix_name"));
    // not imported, but kept as the native type; the server prints the
    // expression normalised (`id * 2` was written)
    assert_eq!(
        t.columns["gen"].native.as_deref(),
        Some("int GENERATED ALWAYS AS (`id` * 2) STORED")
    );
}

#[test]
#[ignore = "needs KPDB_TEST_MYSQL_URL"]
fn a_cancelled_read_returns_nothing() {
    let db = TestDb::with(
        Server::Mysql,
        "CREATE TABLE a (id int); CREATE TABLE b (id int)",
    );
    let cancel = CancelToken::new();
    let c2 = cancel.clone();
    let mut stop = move |p: &Progress| {
        if matches!(p, Progress::Listed { .. }) {
            c2.cancel();
        }
    };
    let mut ctl = Control {
        cancel: &cancel,
        progress: &mut stop,
    };
    let e = MysqlReader::connect(&db.url)
        .unwrap()
        .read(&Default::default(), &mut ctl);
    assert_eq!(e.unwrap_err(), IntrospectError::Cancelled);
}

#[test]
#[ignore = "needs KPDB_TEST_MYSQL_URL"]
fn a_url_without_a_database_is_refused_with_advice() {
    let admin = Server::Mysql.admin_url();
    let e = read_with(
        &mut MysqlReader::connect(&admin).unwrap(),
        &Default::default(),
    )
    .unwrap_err();
    assert!(e.to_string().contains("database"), "{e}");
}

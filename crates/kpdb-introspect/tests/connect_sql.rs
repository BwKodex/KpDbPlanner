//! `connect` knows the MySQL, MariaDB and MSSQL dialects.
mod common;

use common::mysql::{Server, TestDb};
use kpdb_introspect::connect::{connect, DIALECTS};

#[test]
fn every_dialect_has_a_live_reader() {
    for d in ["postgresql", "sqlite", "mysql", "mariadb", "mssql"] {
        assert!(DIALECTS.contains(&d), "{d} in {DIALECTS:?}");
    }
}

#[test]
fn bad_locations_are_refused_without_a_server() {
    for (dialect, bad) in [
        ("mysql", "not a url"),
        ("mariadb", "postgres://x"),
        ("mssql", "not a url"),
        ("mssql", "mysql://x"),
    ] {
        let e = connect(dialect, bad).err().unwrap_or_else(|| panic!("{dialect} {bad}"));
        assert_eq!(e.to_diagnostic().code, "KP1255", "{dialect} {bad}: {e}");
    }
}

#[test]
#[ignore = "needs KPDB_TEST_MYSQL_URL"]
fn a_mysql_server_is_not_accepted_as_mariadb_and_the_other_way_round() {
    let db = TestDb::new(Server::Mysql);
    let e = connect("mariadb", &db.url).err().unwrap();
    assert!(e.to_string().contains("MySQL"), "{e}");
    assert_eq!(connect("mysql", &db.url).unwrap().dialect(), "mysql");
}

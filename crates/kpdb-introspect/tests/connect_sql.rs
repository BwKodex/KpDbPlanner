//! `connect` knows the MySQL, MariaDB and MSSQL dialects.
mod common;

use common::mysql::{Server, TestDb};
use kpdb_introspect::connect::{connect, DIALECTS};
use kpdb_introspect::mssql_reader::parse_location;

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
        let e = connect(dialect, bad)
            .err()
            .unwrap_or_else(|| panic!("{dialect} {bad}"));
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

#[test]
fn mssql_urls_and_ado_strings_are_read() {
    let c =
        parse_location("mssql://app:p%40ss%21@db.example:14330/shop?trust_server_certificate=true")
            .unwrap();
    assert_eq!(c.get_addr(), "db.example:14330");
    let c = parse_location("sqlserver://app:x@db.example/shop").unwrap();
    assert_eq!(c.get_addr(), "db.example:1433");
    let c =
        parse_location("Server=tcp:db.example,1444;User Id=app;Password=x;Database=shop").unwrap();
    assert_eq!(c.get_addr(), "db.example:1444");
    for bad in [
        "mssql://db.example/shop",
        "mssql://:x@/shop",
        "mssql://a:b@h:notaport/d",
    ] {
        assert!(parse_location(bad).is_err(), "{bad}");
    }
}

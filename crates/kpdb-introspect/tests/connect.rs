//! Where a live Source's connection comes from: never the manifest.
use std::collections::HashMap;

use kpdb_introspect::connect::{connect, resolve_location, Request};

fn env(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
    let m: HashMap<String, String> = pairs
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
    move |k| m.get(k).cloned()
}

fn req<'a>(dialect: &'a str, connection: Option<&'a str>) -> Request<'a> {
    Request {
        source: "main-db",
        dialect,
        connection,
        url: None,
        path: None,
    }
}

#[test]
fn the_url_flag_wins_then_a_named_variable_then_the_generic_one() {
    let vars = env(&[
        ("KPDB_URL_PROD", "postgres://named"),
        ("KPDB_URL", "postgres://generic"),
    ]);
    let mut r = req("postgresql", Some("prod"));
    r.url = Some("postgres://flag");
    assert_eq!(resolve_location(&r, &vars).unwrap(), "postgres://flag");
    r.url = None;
    assert_eq!(resolve_location(&r, &vars).unwrap(), "postgres://named");
    let r = req("postgresql", Some("other"));
    assert_eq!(resolve_location(&r, &vars).unwrap(), "postgres://generic");
}

#[test]
fn without_a_connection_name_the_source_name_names_the_variable() {
    let vars = env(&[("KPDB_URL_MAIN_DB", "postgres://by-source")]);
    assert_eq!(
        resolve_location(&req("postgresql", None), &vars).unwrap(),
        "postgres://by-source"
    );
}

#[test]
fn postgresql_falls_back_to_the_libpq_variables() {
    let vars = env(&[
        ("PGHOST", "db.example"),
        ("PGUSER", "reader"),
        ("PGPASSWORD", "s3 cret"),
        ("PGDATABASE", "shop"),
    ]);
    let loc = resolve_location(&req("postgresql", None), &vars).unwrap();
    assert_eq!(
        loc,
        "host='db.example' user='reader' password='s3 cret' dbname='shop'"
    );
}

#[test]
fn sqlite_uses_the_path_of_the_source_and_a_missing_connection_says_what_to_set() {
    let mut r = req("sqlite", None);
    r.path = Some("data/app.db");
    assert_eq!(resolve_location(&r, &env(&[])).unwrap(), "data/app.db");
    let e = resolve_location(&req("postgresql", Some("prod")), &env(&[])).unwrap_err();
    let m = e.to_string();
    assert!(m.contains("KPDB_URL_PROD") && m.contains("--url"), "{m}");
}

#[test]
fn unknown_dialects_and_bad_locations_are_refused() {
    assert!(connect("klingon", "x")
        .err()
        .unwrap()
        .to_string()
        .contains("klingon"));
    assert!(connect("postgresql", "not a url").is_err());
    assert!(connect("sqlite", "/no/such/dir/x.db").is_err());
}

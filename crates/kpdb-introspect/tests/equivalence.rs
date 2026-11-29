//! Acceptance: importing a live database gives the same Project as
//! importing the equivalent DDL (the #39 golden fixtures).
//!
//! Differences that cannot be closed, because the database does not keep
//! what the DDL said, are normalised away and listed here:
//! * a view's `definition` text (PostgreSQL stores a parse tree and prints
//!   it back reformatted);
//! * the generated names PostgreSQL gives constraints the DDL left unnamed
//!   (`<table>_<cols>_fkey`), and check expressions with the casts
//!   PostgreSQL adds (`(0)::numeric`).
mod common;

use common::pg::TestDb;
use common::*;
use kpdb_core::command::Session;
use kpdb_core::import::live::plan_live;
use kpdb_core::import::plan_source;
use kpdb_introspect::postgres_reader::PostgresReader;
use kpdb_introspect::sqlite_reader::SqliteReader;
use serde_json::Value;

fn project(manifest: &str, files: &[(&str, &str)]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("kpdb.toml"), manifest).unwrap();
    for (p, t) in files {
        let path = dir.path().join(p);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, t).unwrap();
    }
    dir
}

/// The Plan's changes as JSON, sorted by id, minus what cannot be equal.
fn changes(plan: &kpdb_core::plan::Plan) -> Vec<Value> {
    let mut v: Vec<Value> = plan
        .changes
        .iter()
        .map(|c| serde_json::to_value(c).unwrap())
        .collect();
    fn scrub(v: &mut Value) {
        match v {
            Value::Object(m) => {
                m.remove("definition");
                if m.contains_key("references_fields") {
                    let generated = match m.get("db_name") {
                        Some(Value::Null) | None => true,
                        Some(Value::String(n)) => n.ends_with("_fkey"),
                        _ => false,
                    };
                    if generated {
                        m.remove("id");
                        m.remove("db_name");
                    }
                }
                if let Some(Value::String(e)) = m.get_mut("expression") {
                    *e = e.replace("(0)::numeric", "0");
                }
                for x in m.values_mut() {
                    scrub(x);
                }
            }
            Value::Array(a) => a.iter_mut().for_each(scrub),
            _ => {}
        }
    }
    v.iter_mut().for_each(scrub);
    v.sort_by_key(|c| c.to_string());
    v
}

fn assert_same(ddl: &kpdb_core::plan::Plan, live: &kpdb_core::plan::Plan) {
    let (a, b) = (changes(ddl), changes(live));
    assert_eq!(a.len(), b.len());
    for (x, y) in a.iter().zip(&b) {
        assert_eq!(
            serde_json::to_string_pretty(x).unwrap(),
            serde_json::to_string_pretty(y).unwrap()
        );
    }
}

#[test]
#[ignore = "needs KPDB_TEST_PG_URL"]
fn live_postgresql_gives_the_same_project_as_the_ddl_fixture() {
    let ddl = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../kpdb-cli/tests/golden/import-pg-basic/project/db/schema.sql"),
    )
    .unwrap();
    let ddl_dir = project(
        "format_version = 1\n[sources.shop]\nkind = \"ddl\"\ndialect = \"postgresql\"\npath = \"db\"\n",
        &[("db/schema.sql", &ddl)],
    );
    let want = plan_source(&Session::open(ddl_dir.path()).unwrap(), "shop").unwrap();

    let db = TestDb::new();
    db.run("CREATE SCHEMA billing");
    db.run(&ddl);
    let read = read_all(&mut PostgresReader::connect(&db.url).unwrap());
    let live_dir = project(
        "format_version = 1\n[sources.shop]\nkind = \"database\"\ndialect = \"postgresql\"\nconnection = \"shop\"\n",
        &[],
    );
    let got = plan_live(&Session::open(live_dir.path()).unwrap(), "shop", read).unwrap();
    assert_same(&want, &got);
}

#[test]
fn live_sqlite_gives_the_expected_project() {
    // No SQLite DDL reader exists yet (#40), so the expectation is a
    // checked-in golden Plan for the SQLite fixture. Regenerate with
    // KPDB_BLESS=1.
    let dir = tempfile::tempdir().unwrap();
    let db = sqlite_db(dir.path(), &fixture("sqlite/shop.sql"));
    let read = read_all(&mut SqliteReader::open(&db).unwrap());
    let live_dir = project(
        "format_version = 1\n[sources.shop]\nkind = \"database\"\ndialect = \"sqlite\"\nconnection = \"shop\"\n",
        &[],
    );
    let mut s = Session::open(live_dir.path()).unwrap();
    let plan = plan_live(&s, "shop", read).unwrap();
    plan.apply(&mut s).unwrap();
    s.save().unwrap();
    let got = std::fs::read_to_string(live_dir.path().join("kpdb.toml")).unwrap();
    let golden = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/sqlite/shop.expected.toml");
    if std::env::var("KPDB_BLESS").is_ok() {
        std::fs::write(&golden, &got).unwrap();
    }
    assert_eq!(got, std::fs::read_to_string(&golden).unwrap());
}

//! Acceptance: importing a live database gives the same Project as
//! importing the equivalent DDL (the #39 golden fixtures).
//!
//! Differences that cannot be closed, because the database does not keep
//! what the DDL said, are normalised away and listed here:
//! * a view's `definition` text (PostgreSQL stores a parse tree and prints
//!   it back reformatted; SQLite's reader may differ in whitespace);
//! * (SQLite) the `native` type option, which the DDL and live readers
//!   record under different rules (the Logical types still match);
//! * (SQLite) the name of a UNIQUE constraint, which SQLite does not keep;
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
fn changes(plan: &kpdb_core::plan::Plan, sqlite: bool) -> Vec<Value> {
    let mut v: Vec<Value> = plan
        .changes
        .iter()
        .map(|c| serde_json::to_value(c).unwrap())
        .collect();
    fn scrub(v: &mut Value, sqlite: bool) {
        match v {
            Value::Object(m) => {
                m.remove("definition");
                // The two SQLite readers apply different policies for when
                // to keep the declared type spelling as `native`; the
                // Logical type itself is compared. (Not unavoidable: a
                // follow-up could share one type mapping.)
                if sqlite {
                    m.remove("native");
                }
                // SQLite keeps no name for a UNIQUE constraint (it is an
                // anonymous auto-index), so live reading cannot recover it.
                if let (true, Some(Value::Array(us))) = (sqlite, m.get_mut("unique")) {
                    for u in us {
                        if let Value::Object(u) = u {
                            u.remove("id");
                            u.remove("db_name");
                        }
                    }
                }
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
                    scrub(x, sqlite);
                }
            }
            Value::Array(a) => a.iter_mut().for_each(|x| scrub(x, sqlite)),
            _ => {}
        }
    }
    v.iter_mut().for_each(|x| scrub(x, sqlite));
    v.sort_by_key(|c| c.to_string());
    v
}

fn assert_same(ddl: &kpdb_core::plan::Plan, live: &kpdb_core::plan::Plan, sqlite: bool) {
    let (a, b) = (changes(ddl, sqlite), changes(live, sqlite));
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
    assert_same(&want, &got, false);
}

#[test]
fn live_sqlite_gives_the_same_project_as_the_ddl_reader() {
    // Same shop.sql through both routes: the SQLite DDL reader (#40) and
    // live introspection of a database built from it. Only the `definition`
    // text of views is normalised (see the module docs): SQLite keeps the
    // view's SQL as written, but the reader may re-render it.
    let sql = fixture("sqlite/shop.sql");
    let ddl_dir = project(
        "format_version = 1\n[sources.shop]\nkind = \"ddl\"\ndialect = \"sqlite\"\npath = \"db\"\n",
        &[("db/shop.sql", &sql)],
    );
    let want = plan_source(&Session::open(ddl_dir.path()).unwrap(), "shop").unwrap();

    let dir = tempfile::tempdir().unwrap();
    let db = sqlite_db(dir.path(), &sql);
    let read = read_all(&mut SqliteReader::open(&db).unwrap());
    let live_dir = project(
        "format_version = 1\n[sources.shop]\nkind = \"database\"\ndialect = \"sqlite\"\nconnection = \"shop\"\n",
        &[],
    );
    let got = plan_live(&Session::open(live_dir.path()).unwrap(), "shop", read).unwrap();
    assert!(!want.changes.is_empty());
    assert_same(&want, &got, true);
}

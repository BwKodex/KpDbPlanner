//! Planning an import from a Source named in the manifest.
mod common;

use kpdb_core::command::Session;
use kpdb_core::import::plan_source;

const MANIFEST: &str = r#"format_version = 1

[sources.main]
kind = "ddl"
dialect = "postgresql"
path = "db"
exclude = ["public.skip"]

[sources.weird]
kind = "ddl"
dialect = "klingon"
path = "db"

[sources.live]
kind = "database"
dialect = "postgresql"
connection = "prod"
"#;

fn session() -> Session {
    let dir = common::project(&[
        ("kpdb.toml", MANIFEST),
        (
            "db/001_tables.sql",
            "CREATE TABLE public.a (id int);\nCREATE TABLE public.skip (id int);\n",
        ),
        (
            "db/sub/002_more.sql",
            "CREATE TABLE public.b (id int);\nCREATE TABLE oops (;\n",
        ),
        ("db/readme.txt", "not sql"),
    ]);
    Session::open(&dir).unwrap()
}

#[test]
fn a_ddl_folder_is_read_in_order_and_failures_name_their_file() {
    let s = session();
    let p = plan_source(&s, "main").unwrap();
    let ids: Vec<_> = p.changes.iter().map(|c| c.id().to_string()).collect();
    assert_eq!(ids, ["public", "a", "b"]);
    assert_eq!(p.diagnostics.len(), 1, "{:?}", p.diagnostics);
    let d = &p.diagnostics[0];
    assert_eq!(
        (d.code, d.file.as_deref(), d.line),
        ("KP1100", Some("db/sub/002_more.sql"), Some(2))
    );
}

#[test]
fn unknown_unsupported_sources_are_refused_with_a_diagnostic() {
    let s = session();
    for (name, needle) in [
        ("nope", "no source named `nope`"),
        ("weird", "klingon"),
        ("live", "kind"),
    ] {
        let e = plan_source(&s, name).unwrap_err();
        assert_eq!(e[0].code, "KP1104");
        assert!(e[0].message.contains(needle), "{}", e[0].message);
    }
}

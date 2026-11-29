//! Manifest Source configuration and the recorded `source` of an Object.
mod common;

const MANIFEST: &str = r#"format_version = 1

[sources.main]
kind = "ddl"
dialect = "postgresql"
path = "sql"
include = ["public.*"]
exclude = ["public.tmp_*"]

[tables.invoice]
db_name = "invoice"

[tables.invoice.source]
source = "main"
dialect = "postgresql"
schema = "public"
db_name = "invoice"
"#;

#[test]
fn sources_and_object_source_are_known_keys() {
    let dir = common::project(&[("kpdb.toml", MANIFEST)]);
    let opened = kpdb_core::open(&dir);
    assert!(opened.diagnostics.is_empty(), "{:?}", opened.diagnostics);
    let m = &opened.project.unwrap().manifest;
    let s = &m.sources["main"];
    assert_eq!(s.dialect, "postgresql");
    assert_eq!(s.exclude, vec!["public.tmp_*"]);
    assert_eq!(
        m.tables["invoice"]
            .source
            .as_ref()
            .unwrap()
            .schema
            .as_deref(),
        Some("public")
    );
}

#[test]
fn a_source_name_that_could_leave_the_sync_folder_is_an_error() {
    for bad in ["../evil", "a/b", "..", ".hidden", "C:x", "a\\\\b", "Up"] {
        let manifest = format!(
            "format_version = 1\n\n[sources.\"{bad}\"]\nkind = \"ddl\"\ndialect = \"postgresql\"\npath = \"sql\"\n"
        );
        let dir = common::project(&[("kpdb.toml", &manifest)]);
        let opened = kpdb_core::open(&dir);
        assert!(
            opened
                .diagnostics
                .iter()
                .any(|d| d.code == kpdb_core::diagnostic::code::INVALID_SOURCE_NAME),
            "{bad}: {:?}",
            opened.diagnostics
        );
    }
}

#[test]
fn baseline_paths_never_leave_the_sync_folder() {
    for bad in ["../evil", "a/b", "..", ".x", "/abs", "a\\b", "", "C:x"] {
        let p = kpdb_core::baseline::path_for(bad);
        let rest = p.strip_prefix("sync/").expect("under sync/");
        assert!(
            !rest.contains('/') && !rest.contains('\\') && !rest.starts_with('.'),
            "{bad} -> {p}"
        );
        assert!(rest.ends_with(".baseline.toml"), "{p}");
    }
    assert_eq!(
        kpdb_core::baseline::path_for("my-src_2"),
        "sync/my-src_2.baseline.toml"
    );
}

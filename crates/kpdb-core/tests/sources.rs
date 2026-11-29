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

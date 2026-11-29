//! The import Plan: Ids, source recording, Groups, collisions, filters, and
//! applying it as one undoable Session step that also writes the Baseline.
mod common;

use kpdb_core::command::Session;
use kpdb_core::import::{postgres, SqlFile};
use kpdb_core::plan::{import::plan, Change, Plan};

const MANIFEST: &str = r#"format_version = 1

[sources.main]
kind = "ddl"
dialect = "postgresql"
path = "sql"
"#;

fn make(manifest: &str, sql: &str) -> (Session, Plan) {
    let dir = common::project(&[("kpdb.toml", manifest)]);
    let s = Session::open(&dir).unwrap();
    let read = postgres::read(&[SqlFile {
        path: "sql/schema.sql".into(),
        text: sql.into(),
    }]);
    let p = plan(s.project(), "main", &s.project().manifest.sources["main"], read, None);
    (s, p)
}

const SQL: &str = "
CREATE TABLE public.customer (id serial PRIMARY KEY, name text NOT NULL);
CREATE TABLE public.\"Order Line\" (
    id serial PRIMARY KEY,
    customer_id integer NOT NULL REFERENCES public.customer (id)
);
CREATE TABLE billing.invoice (id integer PRIMARY KEY);
";

fn added_tables(p: &Plan) -> Vec<(String, Option<String>)> {
    p.changes
        .iter()
        .filter_map(|c| match c {
            Change::AddObject(o) if o.kind == "table" => Some((o.id.clone(), o.group.clone())),
            _ => None,
        })
        .collect()
}

#[test]
fn ids_come_from_db_names_and_schemas_become_top_level_groups() {
    let (_, p) = make(MANIFEST, SQL);
    assert!(p.diagnostics.is_empty(), "{:?}", p.diagnostics);
    let groups: Vec<_> = p
        .changes
        .iter()
        .filter_map(|c| match c {
            Change::AddGroup { id, parent, .. } => Some((id.as_str(), parent.clone())),
            _ => None,
        })
        .collect();
    assert_eq!(groups, [("public", None), ("billing", None)]);
    assert_eq!(
        added_tables(&p),
        [
            ("customer".to_string(), Some("public".to_string())),
            ("order_line".to_string(), Some("public".to_string())),
            ("invoice".to_string(), Some("billing".to_string())),
        ]
    );
}

#[test]
fn applying_creates_the_project_content_in_one_undoable_step() {
    let (mut s, p) = make(MANIFEST, SQL);
    p.apply(&mut s).unwrap_or_else(|r| panic!("{:?}", r.diagnostics));
    let m = &s.project().manifest;
    assert_eq!(m.tables.len(), 3);
    let line = &m.tables["order_line"];
    assert_eq!(line.group.as_deref(), Some("public"));
    assert_eq!(line.db_name.as_deref(), Some("Order Line"));
    let src = line.source.as_ref().unwrap();
    assert_eq!(
        (src.source.as_deref(), src.dialect.as_deref(), src.schema.as_deref(), src.db_name.as_deref()),
        (Some("main"), Some("postgresql"), Some("public"), Some("Order Line"))
    );
    assert_eq!(line.foreign_keys.values().next().unwrap().references, "customer");
    assert!(m.groups.contains_key("billing"));
    assert!(s.diagnostics().iter().all(|d| !d.is_error()), "{:?}", s.diagnostics());
    // the Baseline is part of the same step
    assert!(s.file_text("sync/main.baseline.toml").unwrap().contains("order_line"));
    assert!(s.undo().unwrap());
    assert!(s.project().manifest.tables.is_empty());
    assert!(s.file_text("sync/main.baseline.toml").is_none());
    assert!(!s.can_undo());
}

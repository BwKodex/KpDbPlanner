//! Re-import: a three-way merge of the Source against the Project and the
//! Source's Baseline.
mod common;

use std::fs;
use std::path::{Path, PathBuf};

use kpdb_core::command::Session;
use kpdb_core::import::plan_source;
use kpdb_core::plan::Plan;

const MANIFEST: &str = r#"format_version = 1

[sources.main]
kind = "ddl"
dialect = "postgresql"
path = "db"
"#;

pub const V1: &str = "
CREATE TABLE public.customer (id serial PRIMARY KEY, name text NOT NULL, age integer);
COMMENT ON TABLE public.customer IS 'People we sell to';
CREATE TABLE public.orders (
    id serial PRIMARY KEY,
    customer_id integer NOT NULL REFERENCES public.customer (id),
    total numeric(10,2) NOT NULL
);
";

/// A Project with Source `main` holding `sql`, imported once and saved.
fn imported(sql: &str) -> PathBuf {
    let dir = common::project(&[("kpdb.toml", MANIFEST), ("db/schema.sql", sql)]);
    let mut s = Session::open(&dir).unwrap();
    let plan = plan_source(&s, "main").unwrap();
    plan.apply(&mut s).unwrap();
    s.save().unwrap();
    dir
}

fn set_source(dir: &Path, sql: &str) {
    fs::write(dir.join("db/schema.sql"), sql).unwrap();
}

fn replan(dir: &Path) -> Plan {
    let s = Session::open(dir).unwrap();
    plan_source(&s, "main").unwrap()
}

#[test]
fn re_importing_an_unchanged_source_gives_an_empty_plan() {
    let dir = imported(V1);
    let p = replan(&dir);
    assert!(p.is_empty(), "{}", p.render());
    assert!(p.diagnostics.is_empty(), "{:?}", p.diagnostics);
    assert!(p.conflicts.is_empty() && p.renames.is_empty());
}

/// Apply `plan` to the Project in `dir` and save; returns the manifest text.
fn apply(dir: &Path, plan: &Plan) -> String {
    let mut s = Session::open(dir).unwrap();
    plan.apply(&mut s).unwrap();
    assert!(s.diagnostics().iter().all(|d| !d.is_error()), "{:?}", s.diagnostics());
    s.save().unwrap();
    common::read(dir, "kpdb.toml")
}

const V2: &str = "
CREATE TABLE public.customer (id serial PRIMARY KEY, name text NOT NULL, age text, email text);
COMMENT ON TABLE public.customer IS 'People we sell to';
CREATE TABLE public.orders (
    id serial PRIMARY KEY,
    customer_id integer NOT NULL REFERENCES public.customer (id),
    total numeric(10,2) NOT NULL
);
";

#[test]
fn source_changes_update_the_project_and_the_baseline() {
    let dir = imported(V1);
    set_source(&dir, V2);
    let p = replan(&dir);
    assert!(p.conflicts.is_empty(), "{:?}", p.conflicts);
    assert_eq!(p.changes.len(), 1, "{}", p.render());
    let text = apply(&dir, &p);
    let s = Session::open(&dir).unwrap();
    let t = &s.project().manifest.tables["customer"];
    assert_eq!(t.fields["age"].ty, "string");
    assert!(t.fields["age"].nullable);
    assert_eq!(t.fields["email"].ty, "string");
    assert!(text.contains("email"), "{text}");
    // the Baseline now holds the new Source: nothing left to do
    let again = replan(&dir);
    assert!(again.is_empty(), "{}", again.render());
}

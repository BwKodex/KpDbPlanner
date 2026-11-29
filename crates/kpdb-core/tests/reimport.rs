//! Re-import: a three-way merge of the Source against the Project and the
//! Source's Baseline.
mod common;

use std::fs;
use std::path::{Path, PathBuf};

use kpdb_core::command::{EditField, FieldEdit, Session};
use kpdb_core::import::model::QualName;
use kpdb_core::import::plan_source;
use kpdb_core::merge::Resolution;
use kpdb_core::plan::{Change, Decisions, Plan};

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
    assert!(
        s.diagnostics().iter().all(|d| !d.is_error()),
        "{:?}",
        s.diagnostics()
    );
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

/// Run `edit` against the Project in `dir` and save.
fn project_edit(dir: &Path, f: impl FnOnce(&mut Session)) {
    let mut s = Session::open(dir).unwrap();
    f(&mut s);
    s.save().unwrap();
}

#[test]
fn project_only_data_survives_a_re_import() {
    let dir = imported(V1);
    // display names, a Group, a Project-only Table, a Layout, a Field comment
    let manifest = common::read(&dir, "kpdb.toml");
    let manifest = manifest
        .replace("[tables.customer]", "[tables.customer]\ndisplay_name = \"Customer\"")
        .replace("[tables.customer.fields.age]", "[tables.customer.fields.age]\ndisplay_name = \"Age in years\"\ncomment = \"self reported\"");
    let manifest = format!(
        "{manifest}\n[groups.notes]\ndisplay_name = \"My notes\"\n\n[tables.scratch]\ngroup = \"notes\"\ndisplay_name = \"Scratch\"\n\n[tables.scratch.fields.id]\ntype = \"integer\"\n"
    );
    fs::write(dir.join("kpdb.toml"), manifest).unwrap();
    let layout = "format_version = 1\n\n[entries.customer]\nparent = \"public\"\nx = 40\ny = 50\n";
    fs::create_dir_all(dir.join("layouts")).unwrap();
    fs::write(dir.join("layouts/mine.toml"), layout).unwrap();

    set_source(&dir, V2);
    let p = replan(&dir);
    assert!(p.conflicts.is_empty(), "{:?}", p.conflicts);
    let text = apply(&dir, &p);
    for kept in [
        "display_name = \"Customer\"",
        "Age in years",
        "self reported",
        "My notes",
        "[tables.scratch]",
        "Scratch",
    ] {
        assert!(text.contains(kept), "lost `{kept}`:\n{text}");
    }
    assert_eq!(common::read(&dir, "layouts/mine.toml"), layout);
    assert!(replan(&dir).is_empty());
}

#[test]
fn a_change_on_both_sides_is_a_conflict_until_resolved() {
    let dir = imported(V1);
    project_edit(&dir, |s| {
        s.apply(&EditField {
            table: "customer".into(),
            id: "age".into(),
            edits: vec![FieldEdit::Type("float".into())],
        })
        .unwrap();
    });
    set_source(&dir, V2); // age integer -> text, and an email column
    let p = replan(&dir);
    assert_eq!(p.conflicts.len(), 1, "{}", p.render());
    assert_eq!(p.conflicts[0].key, "customer/field:age/type");
    assert!(p.diagnostics.iter().any(|d| d.code == "KP1300"));
    // everything else still merges: the new column comes in
    apply(&dir, &p);
    let s = Session::open(&dir).unwrap();
    let t = &s.project().manifest.tables["customer"];
    assert_eq!(t.fields["age"].ty, "float");
    assert!(t.fields.contains_key("email"));
    // the conflict is still there next time ...
    assert_eq!(replan(&dir).conflicts.len(), 1);

    // ... until resolved
    let mut d = Decisions::default();
    d.resolutions
        .by_key
        .insert("customer/field:age/type".into(), Resolution::Source);
    let s = Session::open(&dir).unwrap();
    let plan = kpdb_core::import::plan_source_with(&s, "main", &d).unwrap();
    assert!(plan.conflicts.is_empty());
    apply(&dir, &plan);
    let s = Session::open(&dir).unwrap();
    assert_eq!(
        s.project().manifest.tables["customer"].fields["age"].ty,
        "string"
    );
    assert!(replan(&dir).is_empty());
}

#[test]
fn objects_gone_from_the_source_are_removed_when_the_project_left_them_alone() {
    let dir = imported(V1);
    set_source(&dir, "CREATE TABLE public.customer (id serial PRIMARY KEY, name text NOT NULL, age integer);\nCOMMENT ON TABLE public.customer IS 'People we sell to';");
    let p = replan(&dir);
    assert!(
        matches!(p.changes.as_slice(), [Change::RemoveObject { id }, ..] if id == "orders"),
        "{}",
        p.render()
    );
    let text = apply(&dir, &p);
    assert!(!text.contains("[tables.orders]"), "{text}");
    assert!(replan(&dir).is_empty());
}

#[test]
fn a_removal_is_a_conflict_when_the_project_changed_the_object() {
    let dir = imported(V1);
    project_edit(&dir, |s| {
        s.apply(&EditField {
            table: "orders".into(),
            id: "total".into(),
            edits: vec![FieldEdit::Comment(Some("gross".into()))],
        })
        .unwrap();
    });
    set_source(&dir, "CREATE TABLE public.customer (id serial PRIMARY KEY, name text NOT NULL, age integer);\nCOMMENT ON TABLE public.customer IS 'People we sell to';");
    let p = replan(&dir);
    assert!(p.changes.is_empty(), "{}", p.render());
    assert_eq!(p.conflicts[0].key, "orders");
}

const RENAMED: &str = "
CREATE TABLE public.client (id serial PRIMARY KEY, name text NOT NULL, age integer);
COMMENT ON TABLE public.client IS 'People we sell to';
CREATE TABLE public.orders (
    id serial PRIMARY KEY,
    customer_id integer NOT NULL REFERENCES public.client (id),
    total numeric(10,2) NOT NULL
);
";

#[test]
fn a_renamed_table_shows_as_removed_plus_new_with_a_suggested_match() {
    let dir = imported(V1);
    set_source(&dir, RENAMED);
    let p = replan(&dir);
    assert!(
        p.changes
            .iter()
            .any(|c| matches!(c, Change::RemoveObject { id } if id == "customer")),
        "{}",
        p.render()
    );
    assert!(p
        .changes
        .iter()
        .any(|c| matches!(c, Change::AddObject(o) if o.id == "client")));
    assert_eq!(p.renames.len(), 1);
    assert_eq!(p.renames[0].id, "customer");
    assert_eq!(p.renames[0].to, QualName::new(Some("public"), "client"));
    assert!(p.diagnostics.iter().any(|d| d.code == "KP1301"));
}

#[test]
fn accepting_a_rename_keeps_the_id_comments_and_layout_entry() {
    let dir = imported(V1);
    let layout = "format_version = 1\n\n[entries.customer]\nparent = \"public\"\nx = 40\ny = 50\n";
    fs::create_dir_all(dir.join("layouts")).unwrap();
    fs::write(dir.join("layouts/mine.toml"), layout).unwrap();
    project_edit(&dir, |s| {
        s.apply(&EditField {
            table: "customer".into(),
            id: "name".into(),
            edits: vec![FieldEdit::Comment(Some("legal name".into()))],
        })
        .unwrap();
    });
    set_source(&dir, RENAMED);

    // not accepted: the Project edited it, so removing it is a conflict
    let p = replan(&dir);
    assert_eq!(p.conflicts[0].key, "customer");
    assert_eq!(p.renames.len(), 1);

    // accepted: the Id stays, nothing is removed or added
    let mut d = Decisions::default();
    d.renames
        .insert("customer".into(), QualName::new(Some("public"), "client"));
    let s = Session::open(&dir).unwrap();
    let p = kpdb_core::import::plan_source_with(&s, "main", &d).unwrap();
    assert!(
        !p.changes
            .iter()
            .any(|c| matches!(c, Change::RemoveObject { .. } | Change::AddObject(_))),
        "{}",
        p.render()
    );
    assert!(p.renames.is_empty());
    let text = apply(&dir, &p);
    let s = Session::open(&dir).unwrap();
    let m = &s.project().manifest;
    assert!(!m.tables.contains_key("client"));
    let t = &m.tables["customer"];
    assert_eq!(t.db_name.as_deref(), Some("client"));
    assert_eq!(
        t.source.as_ref().unwrap().db_name.as_deref(),
        Some("client")
    );
    assert_eq!(
        t.fields["name"].comment.as_deref(),
        Some("legal name"),
        "{text}"
    );
    assert_eq!(common::read(&dir, "layouts/mine.toml"), layout);
    // the foreign key of orders follows the Id, so it is untouched
    assert_eq!(
        m.tables["orders"]
            .foreign_keys
            .values()
            .next()
            .unwrap()
            .references,
        "customer"
    );
    assert!(replan(&dir).is_empty());
}

#[test]
fn unmodelled_features_are_still_reported_on_a_re_import() {
    let dir = imported(V1);
    set_source(
        &dir,
        &format!("{V1}\nCREATE FUNCTION f() RETURNS int AS 'select 1' LANGUAGE sql;"),
    );
    let p = replan(&dir);
    assert!(p.is_empty());
    assert!(
        p.diagnostics.iter().any(|d| d.code == "KP1101"),
        "{:?}",
        p.diagnostics
    );
}

#[test]
fn new_columns_with_defaults_and_types_round_trip_and_the_whole_re_import_undoes_in_one_step() {
    let dir = imported(V1);
    set_source(
        &dir,
        "
CREATE TABLE public.customer (id serial PRIMARY KEY, name text NOT NULL, age integer,
    status varchar(10) NOT NULL DEFAULT 'new', qty numeric(8,2) DEFAULT 0);
COMMENT ON TABLE public.customer IS 'People we sell to';
CREATE TABLE public.orders (
    id serial PRIMARY KEY,
    customer_id integer NOT NULL REFERENCES public.customer (id),
    total numeric(10,2) NOT NULL,
    placed timestamptz DEFAULT now()
);
",
    );
    let p = replan(&dir);
    assert!(p.conflicts.is_empty(), "{:?}", p.conflicts);
    let mut s = Session::open(&dir).unwrap();
    let before = s.project().manifest.tables["customer"].fields.len();
    p.apply(&mut s).unwrap();
    assert!(
        s.diagnostics().iter().all(|d| !d.is_error()),
        "{:?}",
        s.diagnostics()
    );
    let f = &s.project().manifest.tables["customer"].fields;
    assert_eq!(f.len(), before + 2);
    assert_eq!(f["status"].length, Some(10));
    assert_eq!(
        f["status"].default.as_ref().unwrap().value,
        Some(kpdb_core::model::Literal::Str("new".into()))
    );
    assert_eq!(f["qty"].precision, Some(8));
    assert!(s.undo().unwrap());
    assert_eq!(s.project().manifest.tables["customer"].fields.len(), before);
    assert!(s.project().manifest.tables["orders"]
        .fields
        .get("placed")
        .is_none());
    assert!(!s.is_dirty());
    p.apply(&mut s).unwrap();
    s.save().unwrap();
    assert!(replan(&dir).is_empty());
}

#[test]
fn accepting_a_rename_into_another_schema_moves_the_table_to_that_schemas_group() {
    let dir = imported(V1);
    set_source(&dir, &RENAMED.replace("public.client", "crm.client"));
    let mut d = Decisions::default();
    d.renames
        .insert("customer".into(), QualName::new(Some("crm"), "client"));
    let s = Session::open(&dir).unwrap();
    let p = kpdb_core::import::plan_source_with(&s, "main", &d).unwrap();
    assert!(
        p.changes
            .iter()
            .any(|c| matches!(c, Change::AddGroup { id, .. } if id == "crm")),
        "{}",
        p.render()
    );
    apply(&dir, &p);
    let s = Session::open(&dir).unwrap();
    assert_eq!(
        s.project().manifest.tables["customer"].group.as_deref(),
        Some("crm")
    );
    assert!(replan(&dir).is_empty());
}

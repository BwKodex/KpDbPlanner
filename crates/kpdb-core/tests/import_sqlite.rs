//! SQLite DDL reader: SQL text in, Source model and report out.
use kpdb_core::import::model::*;
use kpdb_core::import::{sqlite, ReadResult, SqlFile};

fn read(sql: &str) -> ReadResult {
    sqlite::read(&[SqlFile {
        path: "schema.sql".into(),
        text: sql.into(),
    }])
}

fn table<'a>(r: &'a ReadResult, name: &str) -> &'a SourceTable {
    match &r
        .model
        .objects
        .iter()
        .find(|o| o.name.name == name)
        .unwrap()
        .body
    {
        ObjectBody::Table(t) => t,
        b => panic!("not a table: {b:?}"),
    }
}

fn plain(name: &str) -> QualName {
    QualName::new(None, name)
}

#[test]
fn create_table_maps_declared_types_keys_and_defaults() {
    let r = read(
        "PRAGMA foreign_keys=OFF;
BEGIN TRANSACTION;
CREATE TABLE \"customer\" (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  email TEXT NOT NULL UNIQUE,
  name VARCHAR(80),
  credit NUMERIC(12,2) NOT NULL DEFAULT 0,
  vip BOOLEAN NOT NULL DEFAULT 1,
  created DATETIME DEFAULT CURRENT_TIMESTAMP,
  avatar BLOB,
  score REAL,
  big BIGINT,
  loose,
  CHECK (credit >= 0)
);
INSERT INTO customer VALUES (1, 'a@b.c', 'A', 0, 1, NULL, NULL, 1.5, 2, 3);
COMMIT;",
    );
    assert!(r.diagnostics.is_empty(), "{:?}", r.diagnostics);
    assert_eq!(r.model.objects[0].name, plain("customer"));
    let t = table(&r, "customer");
    assert_eq!(t.primary_key, vec!["id"]);
    let id = &t.columns["id"];
    assert_eq!(
        (id.ty.as_str(), id.bits, id.identity, id.nullable),
        ("integer", Some(64), true, false)
    );
    assert_eq!(t.unique[0].columns, vec!["email"]);
    assert_eq!(
        (t.columns["email"].ty.as_str(), t.columns["email"].nullable),
        ("string", false)
    );
    assert_eq!(t.columns["name"].length, Some(80));
    assert_eq!(
        (t.columns["credit"].precision, t.columns["credit"].scale),
        (Some(12), Some(2))
    );
    assert_eq!(
        t.columns["vip"].default,
        Some(SourceDefault::Bool { value: true })
    );
    assert_eq!(t.columns["created"].ty, "datetime");
    assert!(matches!(
        t.columns["created"].default,
        Some(SourceDefault::Expression { .. })
    ));
    assert_eq!(t.columns["avatar"].ty, "binary");
    assert_eq!(t.columns["score"].ty, "float");
    // the declared type stays in the native option where the Logical type loses it
    assert_eq!(
        (t.columns["big"].bits, t.columns["big"].native.as_deref()),
        (Some(64), Some("bigint"))
    );
    assert_eq!(t.columns["loose"].ty, "string");
    assert_eq!(t.checks.len(), 1);
}

#[test]
fn rowid_alias_is_identity_only_for_a_lone_integer_primary_key() {
    let r = read(
        "CREATE TABLE a (id INTEGER PRIMARY KEY, n INT);
         CREATE TABLE b (id INT PRIMARY KEY);
         CREATE TABLE c (x INTEGER, y INTEGER, PRIMARY KEY (x, y));
         CREATE TABLE d (id INTEGER PRIMARY KEY) WITHOUT ROWID;",
    );
    assert!(table(&r, "a").columns["id"].identity);
    assert!(!table(&r, "b").columns["id"].identity);
    assert!(!table(&r, "c").columns["x"].identity);
    assert_eq!(table(&r, "c").primary_key, vec!["x", "y"]);
    assert!(!table(&r, "d").columns["id"].identity);
}

#[test]
fn foreign_keys_indexes_views_and_unmodelled_features() {
    let r = read(
        "CREATE TABLE parent (id INTEGER PRIMARY KEY);
CREATE TABLE child (
  id INTEGER PRIMARY KEY,
  parent_id INTEGER REFERENCES parent(id) ON DELETE CASCADE,
  other_id INTEGER,
  FOREIGN KEY (other_id) REFERENCES Parent (id) ON UPDATE SET NULL
) STRICT;
CREATE UNIQUE INDEX ix_parent ON child (parent_id);
CREATE INDEX ix_partial ON child (other_id) WHERE other_id > 1;
CREATE INDEX ix_expr ON child (lower(other_id));
CREATE VIEW v AS SELECT id FROM child;
CREATE TRIGGER trg AFTER INSERT ON child BEGIN
  UPDATE child SET other_id = 1 WHERE id = new.id;
  UPDATE child SET parent_id = 1 WHERE id = new.id;
END;
CREATE VIRTUAL TABLE ft USING fts5(a, b);
CREATE TABLE sqlite_sequence(name,seq);
CREATE TABLE after_all (id INTEGER);",
    );
    let c = table(&r, "child");
    assert_eq!(c.foreign_keys[0].references, plain("parent"));
    assert_eq!(c.foreign_keys[0].columns, vec!["parent_id"]);
    assert_eq!(c.foreign_keys[0].on_delete.as_deref(), Some("cascade"));
    // `Parent` finds `parent` (SQLite names are case-insensitive)
    assert_eq!(c.foreign_keys[1].references, plain("parent"));
    assert_eq!(c.foreign_keys[1].on_update.as_deref(), Some("set_null"));
    assert_eq!(c.indexes.len(), 1);
    assert!(c.indexes[0].unique);
    match &r.model.find(&plain("v")).unwrap().body {
        ObjectBody::View(v) => assert_eq!(v.depends_on, vec![plain("child")]),
        b => panic!("{b:?}"),
    }
    assert!(
        r.model.find(&plain("after_all")).is_some(),
        "the trigger body ends at END;"
    );
    assert!(r.model.find(&plain("sqlite_sequence")).is_none());
    let msgs: Vec<String> = r
        .diagnostics
        .iter()
        .map(|d| format!("{} L{} {}", d.code, d.line.unwrap(), d.message))
        .collect();
    let has = |n: &str| msgs.iter().any(|m| m.contains(n));
    assert!(
        has("storage options of table `child` (STRICT)"),
        "{msgs:#?}"
    );
    assert!(has("filtered index `ix_partial`"), "{msgs:#?}");
    assert!(has("expression or filtered index `ix_expr`"), "{msgs:#?}");
    assert!(has("trigger `trg`"), "{msgs:#?}");
    assert!(has("virtual table `ft`"), "{msgs:#?}");
    assert_eq!(msgs.len(), 5, "{msgs:#?}");
}

#[test]
fn generated_columns_and_unknown_types() {
    let r = read(
        "CREATE TABLE g (a INTEGER, b INTEGER GENERATED ALWAYS AS (a+1) VIRTUAL, c TEXT AS (a*2) STORED, d GEOMETRY);",
    );
    let t = table(&r, "g");
    assert!(t.columns["b"]
        .native
        .as_deref()
        .unwrap()
        .contains("AS (a + 1) VIRTUAL"));
    let kinds: Vec<&str> = r.diagnostics.iter().map(|d| d.code).collect();
    assert_eq!(
        kinds.iter().filter(|k| **k == "KP1200").count(),
        2,
        "{:?}",
        r.diagnostics
    );
    assert_eq!(
        kinds.iter().filter(|k| **k == "KP1102").count(),
        1,
        "{:?}",
        r.diagnostics
    );
}

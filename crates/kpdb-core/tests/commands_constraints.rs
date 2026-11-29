//! Seam: constraint commands (primary key, unique, index, check, foreign
//! key) through the command layer's `Session`.

mod common;

use common::{project, read};
use kpdb_core::command::{
    AddCheck, AddIndex, AddUnique, ConstraintKind, DeleteConstraint, Session, SetPrimaryKey,
};

const SHOP: &str = r#"format_version = 1

[tables.customer]
primary_key = ["id"]

[tables.customer.fields.id]
type = "integer"

[tables.customer.fields.email]
type = "string"
"#;

#[test]
fn add_index_appends_a_section_and_undo_restores_the_bytes() {
    let dir = project(&[("kpdb.toml", SHOP)]);
    let mut s = Session::open(&dir).unwrap();
    let applied = s
        .apply(&AddIndex {
            table: "customer".into(),
            id: "by_email".into(),
            fields: vec!["email".into()],
            unique: true,
            db_name: None,
        })
        .unwrap();
    assert_eq!(applied.changed_ids, vec!["customer.by_email".to_string()]);
    let expected = format!(
        "{SHOP}\n[tables.customer.indexes.by_email]\nfields = [\"email\"]\nunique = true\n"
    );
    assert_eq!(s.file_text("kpdb.toml").unwrap(), expected);
    assert!(s.project().manifest.tables["customer"].indexes["by_email"].unique);
    assert_eq!(read(&dir, "kpdb.toml"), SHOP);
    assert!(s.undo().unwrap());
    assert_eq!(s.file_text("kpdb.toml").unwrap(), SHOP);
}

#[test]
fn a_constraint_naming_an_unknown_field_is_rejected_and_changes_nothing() {
    let dir = project(&[("kpdb.toml", SHOP)]);
    let mut s = Session::open(&dir).unwrap();
    let err = s
        .apply(&AddUnique {
            table: "customer".into(),
            id: "u".into(),
            fields: vec!["nope".into()],
            db_name: None,
        })
        .unwrap_err();
    assert_eq!(err.diagnostics[0].code, "KP0104");
    assert_eq!(s.file_text("kpdb.toml").unwrap(), SHOP);
    assert!(!s.can_undo());
}

#[test]
fn primary_key_check_and_delete_constraint_round_trip() {
    let dir = project(&[("kpdb.toml", SHOP)]);
    let mut s = Session::open(&dir).unwrap();
    s.apply(&SetPrimaryKey {
        table: "customer".into(),
        fields: vec!["id".into(), "email".into()],
    })
    .unwrap();
    assert_eq!(
        s.project().manifest.tables["customer"].primary_key,
        vec!["id", "email"]
    );
    s.apply(&AddCheck {
        table: "customer".into(),
        id: "ok".into(),
        expression: "id > 0".into(),
        db_name: None,
    })
    .unwrap();
    assert!(s.project().manifest.tables["customer"]
        .checks
        .contains_key("ok"));
    s.apply(&DeleteConstraint {
        table: "customer".into(),
        kind: ConstraintKind::Check,
        id: "ok".into(),
    })
    .unwrap();
    assert!(s.project().manifest.tables["customer"].checks.is_empty());
    let err = s
        .apply(&DeleteConstraint {
            table: "customer".into(),
            kind: ConstraintKind::Index,
            id: "ghost".into(),
        })
        .unwrap_err();
    assert_eq!(err.diagnostics[0].code, "KP0601");
    while s.undo().unwrap() {}
    assert_eq!(s.file_text("kpdb.toml").unwrap(), SHOP);
}

#[test]
fn constraints_land_in_the_group_file_of_a_split_project() {
    let dir = project(&[
        ("kpdb.toml", "format_version = 1\n"),
        (
            "sales/group.toml",
            "[tables.customer.fields.id]\ntype = \"integer\"\n",
        ),
    ]);
    let mut s = Session::open(&dir).unwrap();
    s.apply(&AddIndex {
        table: "customer".into(),
        id: "i".into(),
        fields: vec!["id".into()],
        unique: false,
        db_name: Some("IX".into()),
    })
    .unwrap();
    assert!(s
        .file_text("sales/group.toml")
        .unwrap()
        .contains("[tables.customer.indexes.i]\nfields = [\"id\"]\ndb_name = \"IX\""));
    assert_eq!(s.file_text("kpdb.toml").unwrap(), "format_version = 1\n");
}

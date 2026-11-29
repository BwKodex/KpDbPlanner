//! Seam: a bulk edit is a single undoable command.

mod common;

use common::project;
use kpdb_core::command::{BulkEditFields, FieldEdit, Session};

const SHOP: &str = r#"format_version = 1

[groups.g]

[tables.a]
group = "g"

[tables.a.fields.x]
type = "string"
length = 10

[tables.a.fields.y]
type = "string"

[tables.b]

[tables.b.fields.x]
type = "string"
"#;

#[test]
fn one_property_on_many_fields_across_files_is_one_undo_step() {
    let dir = project(&[("kpdb.toml", SHOP)]);
    let mut s = Session::open(&dir).unwrap();
    let applied = s
        .apply(&BulkEditFields {
            targets: vec![
                ("a".into(), "x".into()),
                ("a".into(), "y".into()),
                ("b".into(), "x".into()),
            ],
            edits: vec![FieldEdit::Nullable(true), FieldEdit::Length(Some(50))],
        })
        .unwrap();
    assert_eq!(applied.changed_ids, vec!["a.x", "a.y", "b.x"]);
    let m = &s.project().manifest;
    for (t, f) in [("a", "x"), ("a", "y"), ("b", "x")] {
        let fld = &m.tables[t].fields[f];
        assert!(fld.nullable);
        assert_eq!(fld.length, Some(50));
    }
    assert!(s.undo().unwrap());
    assert_eq!(s.file_text("kpdb.toml").unwrap(), SHOP);
    assert!(!s.can_undo());
}

#[test]
fn a_bad_target_rejects_the_whole_bulk_edit() {
    let dir = project(&[("kpdb.toml", SHOP)]);
    let mut s = Session::open(&dir).unwrap();
    let err = s
        .apply(&BulkEditFields {
            targets: vec![("a".into(), "x".into()), ("a".into(), "ghost".into())],
            edits: vec![FieldEdit::Nullable(true)],
        })
        .unwrap_err();
    assert_eq!(err.diagnostics[0].code, "KP0601");
    assert_eq!(s.file_text("kpdb.toml").unwrap(), SHOP);
    assert!(!s.can_undo());
}

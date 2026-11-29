//! Seam: foreign-key commands, including the create-missing-column helper.

mod common;

use common::project;
use kpdb_core::command::{
    AddForeignKey, ConstraintKind, DeleteConstraint, EditForeignKey, Session,
};

const SHOP: &str = r#"format_version = 1

[tables.customer]
primary_key = ["id"]

[tables.customer.fields.id]
type = "integer"
bits = 64

[tables.invoice]
primary_key = ["id"]

[tables.invoice.fields.id]
type = "integer"
"#;

fn fk(create_missing: bool) -> AddForeignKey {
    AddForeignKey {
        table: "invoice".into(),
        id: "customer".into(),
        fields: vec!["customer_id".into()],
        references: "customer".into(),
        references_fields: vec![],
        on_delete: Some("cascade".into()),
        on_update: None,
        db_name: None,
        create_missing,
    }
}

#[test]
fn a_foreign_key_on_a_missing_column_is_rejected_without_the_helper() {
    let dir = project(&[("kpdb.toml", SHOP)]);
    let mut s = Session::open(&dir).unwrap();
    let err = s.apply(&fk(false)).unwrap_err();
    assert_eq!(err.diagnostics[0].code, "KP0104");
    assert_eq!(s.file_text("kpdb.toml").unwrap(), SHOP);
}

#[test]
fn the_helper_creates_the_missing_column_copying_type_and_nullability_in_one_step() {
    let dir = project(&[("kpdb.toml", SHOP)]);
    let mut s = Session::open(&dir).unwrap();
    let applied = s.apply(&fk(true)).unwrap();
    assert!(applied
        .changed_ids
        .contains(&"invoice.customer_id".to_string()));
    let f = &s.project().manifest.tables["invoice"].fields["customer_id"];
    assert_eq!(f.ty, "integer");
    assert_eq!(f.bits, Some(64));
    assert!(!f.nullable);
    assert!(!f.identity);
    let k = &s.project().manifest.tables["invoice"].foreign_keys["customer"];
    assert_eq!(k.references, "customer");
    assert_eq!(k.on_delete.as_deref(), Some("cascade"));
    assert!(s.diagnostics().iter().all(|d| !d.is_error()));
    // column and key are one undoable step
    assert!(s.undo().unwrap());
    assert_eq!(s.file_text("kpdb.toml").unwrap(), SHOP);
    assert!(!s.can_undo());
}

#[test]
fn edit_and_delete_a_foreign_key() {
    let dir = project(&[("kpdb.toml", SHOP)]);
    let mut s = Session::open(&dir).unwrap();
    s.apply(&fk(true)).unwrap();
    s.apply(&EditForeignKey {
        table: "invoice".into(),
        id: "customer".into(),
        on_delete: Some(Some("restrict".into())),
        on_update: Some(Some("cascade".into())),
    })
    .unwrap();
    let k = &s.project().manifest.tables["invoice"].foreign_keys["customer"];
    assert_eq!(k.on_delete.as_deref(), Some("restrict"));
    assert_eq!(k.on_update.as_deref(), Some("cascade"));
    s.apply(&DeleteConstraint {
        table: "invoice".into(),
        kind: ConstraintKind::ForeignKey,
        id: "customer".into(),
    })
    .unwrap();
    assert!(s.project().manifest.tables["invoice"]
        .foreign_keys
        .is_empty());
}

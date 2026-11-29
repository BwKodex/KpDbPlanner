//! Seam: delete with an impact list, and deleting together with every
//! inbound reference as one undoable step.

mod common;

use common::project;
use kpdb_core::command::{BulkDeleteObjects, DeleteObject, IdReservations, ReferenceKind, Session};

const SHOP: &str = r#"format_version = 1

[tables.customer]
primary_key = ["id"]

[tables.customer.fields.id]
type = "integer"

[tables.invoice]
primary_key = ["id"]

[tables.invoice.fields.id]
type = "integer"

[tables.invoice.fields.customer_id]
type = "integer"

[tables.invoice.foreign_keys.customer]
fields = ["customer_id"]
references = "customer"

[views.customer_names]
depends_on = ["customer", "invoice"]

[triggers.customer_audit]
table = "customer"
"#;

struct InLayout;
impl IdReservations for InLayout {
    fn references(&self, id: &str) -> Vec<String> {
        if id == "customer" {
            vec!["Layout \"billing\"".into()]
        } else {
            vec![]
        }
    }
}

#[test]
fn the_impact_list_names_everything_that_references_an_object() {
    let dir = project(&[("kpdb.toml", SHOP)]);
    let mut s = Session::open(&dir).unwrap();
    s.set_reservations(Box::new(InLayout));
    let impact = s.impact("customer");
    let found: Vec<(ReferenceKind, &str)> =
        impact.iter().map(|r| (r.kind, r.from.as_str())).collect();
    assert_eq!(
        found,
        vec![
            (ReferenceKind::ForeignKey, "invoice.customer"),
            (ReferenceKind::ViewDependency, "customer_names"),
            (ReferenceKind::Trigger, "customer_audit"),
            (ReferenceKind::Layout, "Layout \"billing\""),
        ]
    );
    assert!(s.impact("customer_names").is_empty());
}

#[test]
fn delete_is_refused_while_references_remain_and_lists_them() {
    let dir = project(&[("kpdb.toml", SHOP)]);
    let mut s = Session::open(&dir).unwrap();
    let err = s
        .apply(&DeleteObject {
            id: "customer".into(),
            remove_references: false,
        })
        .unwrap_err();
    assert_eq!(err.diagnostics[0].code, "KP0800");
    assert!(err.diagnostics[0].message.contains("invoice.customer"));
    assert_eq!(s.file_text("kpdb.toml").unwrap(), SHOP);
}

#[test]
fn delete_with_reference_removal_is_one_undoable_step() {
    let dir = project(&[("kpdb.toml", SHOP)]);
    let mut s = Session::open(&dir).unwrap();
    let applied = s
        .apply(&DeleteObject {
            id: "customer".into(),
            remove_references: true,
        })
        .unwrap();
    assert!(applied.changed_ids.contains(&"customer".to_string()));
    let m = &s.project().manifest;
    assert!(!m.tables.contains_key("customer"));
    assert!(m.tables["invoice"].foreign_keys.is_empty());
    assert_eq!(m.views["customer_names"].depends_on, vec!["invoice"]);
    assert!(m.triggers.is_empty());
    assert!(s.diagnostics().iter().all(|d| !d.is_error()));
    assert!(s.undo().unwrap());
    assert_eq!(s.file_text("kpdb.toml").unwrap(), SHOP);
    assert!(!s.can_undo());
}

#[test]
fn deleting_an_enum_still_used_by_a_field_is_refused_even_with_removal() {
    let src = r#"format_version = 1

[enums.status.values.a]

[tables.t.fields.s]
type = "enum"
enum = "status"
"#;
    let dir = project(&[("kpdb.toml", src)]);
    let mut s = Session::open(&dir).unwrap();
    let err = s
        .apply(&DeleteObject {
            id: "status".into(),
            remove_references: true,
        })
        .unwrap_err();
    assert_eq!(err.diagnostics[0].code, "KP0800");
    assert_eq!(s.file_text("kpdb.toml").unwrap(), src);
}

#[test]
fn bulk_delete_is_one_step_and_references_inside_the_set_do_not_block() {
    let dir = project(&[("kpdb.toml", SHOP)]);
    let mut s = Session::open(&dir).unwrap();
    s.apply(&BulkDeleteObjects {
        ids: vec!["customer".into(), "invoice".into()],
        remove_references: false,
    })
    .unwrap_err(); // the view still depends on them
    s.apply(&BulkDeleteObjects {
        ids: vec!["customer".into(), "invoice".into()],
        remove_references: true,
    })
    .unwrap();
    assert!(s.project().manifest.tables.is_empty());
    assert!(s.project().manifest.views["customer_names"]
        .depends_on
        .is_empty());
    assert!(s.undo().unwrap());
    assert_eq!(s.file_text("kpdb.toml").unwrap(), SHOP);
    assert!(!s.can_undo());
}

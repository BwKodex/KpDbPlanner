//! Seam: moving Objects between Groups.

mod common;

use common::project;
use kpdb_core::command::{BulkMoveObjects, MoveObject, Session};

const SINGLE: &str = r#"format_version = 1

[groups.sales]

[groups.billing]

# Customers.
[tables.customer]
group = "sales"
primary_key = ["id"]

[tables.customer.fields.id]
type = "integer" # key

[tables.invoice]
group = "billing"

[tables.invoice.fields.id]
type = "integer"

[tables.invoice.fields.customer_id]
type = "integer"

[tables.invoice.foreign_keys.customer]
fields = ["customer_id"]
references = "customer"

[views.recent]
group = "sales"
depends_on = ["customer"]
"#;

#[test]
fn moving_in_a_single_file_project_changes_only_the_group_key() {
    let dir = project(&[("kpdb.toml", SINGLE)]);
    let mut s = Session::open(&dir).unwrap();
    let applied = s
        .apply(&MoveObject {
            id: "customer".into(),
            to: Some("billing".into()),
        })
        .unwrap();
    assert_eq!(applied.changed_ids, vec!["customer".to_string()]);
    assert_eq!(
        s.file_text("kpdb.toml").unwrap(),
        SINGLE.replace(
            "group = \"sales\"\nprimary_key",
            "group = \"billing\"\nprimary_key"
        )
    );
    // to the root removes the key; references still resolve
    s.apply(&MoveObject {
        id: "customer".into(),
        to: None,
    })
    .unwrap();
    assert_eq!(s.project().manifest.tables["customer"].group, None);
    assert!(s.diagnostics().iter().all(|d| !d.is_error()));
    s.undo().unwrap();
    s.undo().unwrap();
    assert_eq!(s.file_text("kpdb.toml").unwrap(), SINGLE);
}

fn split() -> std::path::PathBuf {
    project(&[
        ("kpdb.toml", "format_version = 1\n"),
        (
            "sales/group.toml",
            "display_name = \"Sales\"\n\n# Customers.\n[tables.customer]\nprimary_key = [\"id\"]\n\n[tables.customer.fields.id]\ntype = \"integer\" # key\n\n[tables.customer.indexes.i]\nfields = [\"id\"]\n",
        ),
        (
            "billing/group.toml",
            "[tables.invoice.fields.customer_id]\ntype = \"integer\"\n\n[tables.invoice.foreign_keys.customer]\nfields = [\"customer_id\"]\nreferences = \"customer\"\n",
        ),
    ])
}

#[test]
fn moving_in_a_split_project_moves_the_content_between_files_in_one_step() {
    let dir = split();
    let mut s = Session::open(&dir).unwrap();
    let sales = s.file_text("sales/group.toml").unwrap().to_string();
    let billing = s.file_text("billing/group.toml").unwrap().to_string();
    s.apply(&MoveObject {
        id: "customer".into(),
        to: Some("billing".into()),
    })
    .unwrap();
    assert_eq!(
        s.file_text("sales/group.toml").unwrap().trim_end(),
        "display_name = \"Sales\""
    );
    let b = s.file_text("billing/group.toml").unwrap();
    assert!(
        b.contains("# Customers.\n[tables.customer]\nprimary_key"),
        "{b}"
    );
    assert!(
        b.contains("[tables.customer.fields.id]\ntype = \"integer\" # key"),
        "{b}"
    );
    assert!(b.contains("[tables.customer.indexes.i]"), "{b}");
    let m = &s.project().manifest;
    assert_eq!(m.tables["customer"].group.as_deref(), Some("billing"));
    assert_eq!(
        m.tables["invoice"].foreign_keys["customer"].references,
        "customer"
    );
    assert!(
        s.diagnostics().iter().all(|d| !d.is_error()),
        "{:?}",
        s.diagnostics()
    );
    assert!(s.undo().unwrap());
    assert_eq!(s.file_text("sales/group.toml").unwrap(), sales);
    assert_eq!(s.file_text("billing/group.toml").unwrap(), billing);
    assert!(!s.can_undo());
}

#[test]
fn moving_to_the_root_of_a_split_project_and_bulk_moves() {
    let dir = split();
    let mut s = Session::open(&dir).unwrap();
    s.apply(&BulkMoveObjects {
        ids: vec!["customer".into(), "invoice".into()],
        to: None,
    })
    .unwrap();
    let root = s.file_text("kpdb.toml").unwrap();
    assert!(
        root.contains("[tables.customer]") && root.contains("[tables.invoice."),
        "{root}"
    );
    assert!(s
        .project()
        .manifest
        .tables
        .values()
        .all(|t| t.group.is_none()));
    assert!(s.undo().unwrap());
    assert!(!s.can_undo());
}

#[test]
fn moving_to_an_unknown_group_or_unknown_object_is_rejected() {
    let dir = project(&[("kpdb.toml", SINGLE)]);
    let mut s = Session::open(&dir).unwrap();
    let e = s
        .apply(&MoveObject {
            id: "customer".into(),
            to: Some("nope".into()),
        })
        .unwrap_err();
    assert_eq!(e.diagnostics[0].code, "KP0601");
    let e = s
        .apply(&MoveObject {
            id: "nope".into(),
            to: None,
        })
        .unwrap_err();
    assert_eq!(e.diagnostics[0].code, "KP0601");
    assert!(!s.can_undo());
}

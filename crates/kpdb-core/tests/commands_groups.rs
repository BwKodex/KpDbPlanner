//! Seam: Group commands, in single-file and split Projects.

mod common;

use common::project;
use kpdb_core::command::{AddGroup, DeleteGroup, EditGroup, GroupContents, GroupEdit, Session};

const SINGLE: &str = r#"format_version = 1

[groups.sales]
display_name = "Sales"

[groups.sales.groups.eu]

[groups.billing]

[tables.customer]
group = "sales"
primary_key = ["id"]

[tables.customer.fields.id]
type = "integer"

[tables.order]
group = "eu"

[tables.order.fields.id]
type = "integer"

[tables.order.fields.customer_id]
type = "integer"

[tables.order.foreign_keys.customer]
fields = ["customer_id"]
references = "customer"
"#;

fn split() -> std::path::PathBuf {
    project(&[
        ("kpdb.toml", "format_version = 1\n"),
        (
            "sales/group.toml",
            "display_name = \"Sales\"\n\n[tables.customer]\nprimary_key = [\"id\"]\n\n[tables.customer.fields.id]\ntype = \"integer\"\n",
        ),
        (
            "sales/eu/group.toml",
            "[tables.order.fields.id]\ntype = \"integer\"\n\n[tables.order.fields.customer_id]\ntype = \"integer\"\n\n[tables.order.foreign_keys.customer]\nfields = [\"customer_id\"]\nreferences = \"customer\"\n",
        ),
        ("billing/group.toml", ""),
    ])
}

#[test]
fn add_and_edit_a_nested_group_in_a_single_file_project() {
    let dir = project(&[("kpdb.toml", SINGLE)]);
    let mut s = Session::open(&dir).unwrap();
    let applied = s
        .apply(&AddGroup {
            id: "us".into(),
            parent: Some("sales".into()),
            display_name: Some("US".into()),
            comment: None,
            color: None,
        })
        .unwrap();
    assert_eq!(applied.changed_ids, vec!["us".to_string()]);
    assert!(s.project().manifest.groups["sales"]
        .groups
        .contains_key("us"));
    s.apply(&EditGroup {
        id: "us".into(),
        edits: vec![
            GroupEdit::Color(Some("#336699".into())),
            GroupEdit::DisplayName(None),
        ],
    })
    .unwrap();
    let us = &s.project().manifest.groups["sales"].groups["us"];
    assert_eq!(us.color.as_deref(), Some("#336699"));
    assert_eq!(us.display_name, None);
    while s.undo().unwrap() {}
    assert_eq!(s.file_text("kpdb.toml").unwrap(), SINGLE);
}

#[test]
fn a_new_group_id_must_be_unused_by_any_group_or_object() {
    let dir = project(&[("kpdb.toml", SINGLE)]);
    let mut s = Session::open(&dir).unwrap();
    for id in ["eu", "customer"] {
        let e = s
            .apply(&AddGroup {
                id: id.into(),
                parent: None,
                display_name: None,
                comment: None,
                color: None,
            })
            .unwrap_err();
        assert_eq!(e.diagnostics[0].code, "KP0602");
    }
}

#[test]
fn adding_a_group_to_a_split_project_creates_its_file_and_undo_removes_it() {
    let dir = split();
    let mut s = Session::open(&dir).unwrap();
    s.apply(&AddGroup {
        id: "us".into(),
        parent: Some("sales".into()),
        display_name: Some("US".into()),
        comment: None,
        color: None,
    })
    .unwrap();
    assert_eq!(
        s.file_text("sales/us/group.toml").unwrap(),
        "display_name = \"US\"\n"
    );
    s.apply(&EditGroup {
        id: "us".into(),
        edits: vec![GroupEdit::Comment(Some("c".into()))],
    })
    .unwrap();
    assert!(s
        .file_text("sales/us/group.toml")
        .unwrap()
        .contains("comment = \"c\""));
    s.save().unwrap();
    assert!(dir.join("sales/us/group.toml").exists());
    while s.undo().unwrap() {}
    assert_eq!(s.file_text("sales/us/group.toml"), None);
    s.save().unwrap();
    assert!(!dir.join("sales/us").exists());
}

#[test]
fn deleting_a_group_moves_its_contents_to_the_parent_by_default_single_file() {
    let dir = project(&[("kpdb.toml", SINGLE)]);
    let mut s = Session::open(&dir).unwrap();
    s.apply(&DeleteGroup {
        id: "sales".into(),
        contents: GroupContents::MoveToParent,
    })
    .unwrap();
    let m = &s.project().manifest;
    assert!(!m.groups.contains_key("sales"));
    assert!(m.groups.contains_key("eu"), "child group moves to the root");
    assert_eq!(m.tables["customer"].group, None);
    assert_eq!(m.tables["order"].group.as_deref(), Some("eu"));
    assert!(
        s.diagnostics().iter().all(|d| !d.is_error()),
        "{:?}",
        s.diagnostics()
    );
    assert!(s.undo().unwrap());
    assert_eq!(s.file_text("kpdb.toml").unwrap(), SINGLE);
    assert!(!s.can_undo());
}

#[test]
fn deleting_a_group_moves_its_contents_to_the_parent_by_default_split() {
    let dir = split();
    let mut s = Session::open(&dir).unwrap();
    let before: Vec<_> = [
        "kpdb.toml",
        "sales/group.toml",
        "sales/eu/group.toml",
        "billing/group.toml",
    ]
    .iter()
    .map(|f| s.file_text(f).map(String::from))
    .collect();
    s.apply(&DeleteGroup {
        id: "sales".into(),
        contents: GroupContents::MoveToParent,
    })
    .unwrap();
    assert_eq!(s.file_text("sales/group.toml"), None);
    assert_eq!(s.file_text("sales/eu/group.toml"), None);
    assert!(s
        .file_text("eu/group.toml")
        .unwrap()
        .contains("[tables.order.fields.id]"));
    assert!(s
        .file_text("kpdb.toml")
        .unwrap()
        .contains("[tables.customer]\nprimary_key"));
    let m = &s.project().manifest;
    assert_eq!(m.tables["customer"].group, None);
    assert_eq!(m.tables["order"].group.as_deref(), Some("eu"));
    assert!(
        s.diagnostics().iter().all(|d| !d.is_error()),
        "{:?}",
        s.diagnostics()
    );
    s.save().unwrap();
    assert!(!dir.join("sales").exists());
    assert!(s.undo().unwrap());
    let after: Vec<_> = [
        "kpdb.toml",
        "sales/group.toml",
        "sales/eu/group.toml",
        "billing/group.toml",
    ]
    .iter()
    .map(|f| s.file_text(f).map(String::from))
    .collect();
    assert_eq!(before, after);
    assert_eq!(s.file_text("eu/group.toml"), None);
}

#[test]
fn deleting_a_group_on_request_deletes_its_contents_and_checks_outside_references() {
    let src = SINGLE.replace(
        "[tables.customer.fields.id]\ntype = \"integer\"\n",
        "[tables.customer.fields.id]\ntype = \"integer\"\n\n[views.v]\ndepends_on = [\"customer\"]\n",
    );
    let dir = project(&[("kpdb.toml", &src)]);
    let mut s = Session::open(&dir).unwrap();
    let e = s
        .apply(&DeleteGroup {
            id: "sales".into(),
            contents: GroupContents::Delete {
                remove_references: false,
            },
        })
        .unwrap_err();
    assert_eq!(e.diagnostics[0].code, "KP0800");
    s.apply(&DeleteGroup {
        id: "sales".into(),
        contents: GroupContents::Delete {
            remove_references: true,
        },
    })
    .unwrap();
    let m = &s.project().manifest;
    assert!(m.tables.is_empty() && !m.groups.contains_key("sales"));
    assert!(m.views["v"].depends_on.is_empty());
    assert!(s.undo().unwrap());
    assert_eq!(s.file_text("kpdb.toml").unwrap(), src);
}

#[test]
fn deleting_a_group_with_contents_in_a_split_project_removes_its_directory() {
    let dir = split();
    let mut s = Session::open(&dir).unwrap();
    s.apply(&DeleteGroup {
        id: "sales".into(),
        contents: GroupContents::Delete {
            remove_references: true,
        },
    })
    .unwrap();
    assert!(s.project().manifest.tables.is_empty());
    s.save().unwrap();
    assert!(!dir.join("sales").exists());
    assert!(dir.join("billing/group.toml").exists());
    let e = s
        .apply(&DeleteGroup {
            id: "ghost".into(),
            contents: GroupContents::MoveToParent,
        })
        .unwrap_err();
    assert_eq!(e.diagnostics[0].code, "KP0601");
}

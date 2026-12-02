//! Seam: the editing commands of `AppCore` (`edit`, `inspector`, `impact`,
//! save). Driven exactly as the IPC handlers do.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use kpdb_app::{AppCore, Attr, EditRequest};

static N: AtomicU32 = AtomicU32::new(0);

const PROJECT: &str = r#"format_version = 1
name = "shop"

[groups.sales]
display_name = "Sales"

[tables.customer]
group = "sales"
display_name = "Customer"
primary_key = ["id"]

[tables.customer.fields.id]
type = "integer"
identity = true

[tables.customer.fields.name]
type = "string"
length = 80

[tables.order]
group = "sales"
primary_key = ["id"]

[tables.order.fields.id]
type = "integer"

[tables.order.fields.customer_id]
type = "integer"

[tables.order.foreign_keys.fk_customer]
fields = ["customer_id"]
references = "customer"

[views.recent]
group = "sales"
definition = "select 1"
depends_on = ["order"]
"#;

fn project() -> (AppCore, PathBuf) {
    let dir = std::env::temp_dir().join(format!(
        "kpdb-edit-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::SeqCst)
    ));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("kpdb.toml"), PROJECT).unwrap();
    let app = AppCore::new();
    app.open_project(Path::new(&dir)).unwrap();
    (app, dir)
}

fn attr(key: &str, value: Option<&str>) -> Attr {
    Attr {
        key: key.into(),
        value: value.map(String::from),
    }
}

fn field<'a>(i: &'a kpdb_app::Inspector, id: &str) -> &'a kpdb_app::FieldInspector {
    i.table
        .as_ref()
        .unwrap()
        .fields
        .iter()
        .find(|f| f.id == id)
        .unwrap()
}

#[test]
fn the_inspector_lists_every_part_of_a_table() {
    let (app, _) = project();
    let i = app.inspector("order").unwrap();
    assert_eq!(i.kind, "table");
    let t = i.table.as_ref().unwrap();
    assert_eq!(t.primary_key, vec!["id"]);
    assert_eq!(t.foreign_keys[0].id, "fk_customer");
    assert_eq!(t.foreign_keys[0].references, "customer");
    let c = app.inspector("customer").unwrap();
    assert_eq!(field(&c, "name").length, Some(80));
    assert_eq!(c.display_name, "Customer");
    let g = app.inspector("sales").unwrap();
    assert_eq!(g.kind, "group");
    assert_eq!(g.child_objects, 3);
    assert!(app.inspector("nope").is_err());
}

#[test]
fn editing_a_field_changes_the_project_and_undo_reverts_it() {
    let (app, _) = project();
    let ev = app
        .edit(EditRequest::EditField {
            table: "customer".into(),
            id: "name".into(),
            attrs: vec![
                attr("length", Some("120")),
                attr("nullable", Some("true")),
                attr("comment", Some("full name")),
            ],
        })
        .unwrap();
    assert_eq!(ev.changed_ids, vec!["customer.name".to_string()]);
    assert!(ev.status.dirty && ev.status.can_undo);
    let f = app.inspector("customer").unwrap();
    let f = field(&f, "name");
    assert_eq!(f.length, Some(120));
    assert!(f.nullable);
    assert_eq!(f.comment.as_deref(), Some("full name"));
    app.undo().unwrap();
    let f = app.inspector("customer").unwrap();
    let f = field(&f, "name");
    assert_eq!(
        (f.length, f.nullable, f.comment.clone()),
        (Some(80), false, None)
    );
}

#[test]
fn a_rejected_edit_carries_its_reason_and_changes_nothing() {
    let (app, _) = project();
    // `unsigned` does not apply to a string
    let err = app
        .edit(EditRequest::EditField {
            table: "customer".into(),
            id: "name".into(),
            attrs: vec![attr("unsigned", Some("true"))],
        })
        .unwrap_err();
    assert_eq!(err.diagnostics[0].code, "KP0110");
    assert!(!app.summary().unwrap().status.dirty);
    // a value that is not a number
    let err = app
        .edit(EditRequest::EditField {
            table: "customer".into(),
            id: "name".into(),
            attrs: vec![attr("length", Some("wide"))],
        })
        .unwrap_err();
    assert_eq!(err.diagnostics[0].code, "KP1530");
    // an unknown attribute
    let err = app
        .edit(EditRequest::EditField {
            table: "customer".into(),
            id: "name".into(),
            attrs: vec![attr("colour", Some("red"))],
        })
        .unwrap_err();
    assert_eq!(err.diagnostics[0].code, "KP1530");
    assert!(!app.summary().unwrap().status.dirty);
}

#[test]
fn deleting_shows_its_impact_and_needs_confirmation_to_remove_references() {
    let (app, _) = project();
    let impact = app.impact("customer").unwrap();
    assert_eq!(impact.references.len(), 1);
    assert_eq!(impact.references[0].kind, "foreign_key");
    assert_eq!(impact.references[0].owner, "order");
    assert!(impact.references[0].removable);
    // without confirmation the delete is refused and nothing changes
    let err = app
        .edit(EditRequest::DeleteObject {
            id: "customer".into(),
            remove_references: false,
        })
        .unwrap_err();
    assert_eq!(err.diagnostics[0].code, "KP0800");
    assert!(app.inspector("customer").is_ok());
    // confirmed
    app.edit(EditRequest::DeleteObject {
        id: "customer".into(),
        remove_references: true,
    })
    .unwrap();
    assert!(app.inspector("customer").is_err());
    assert!(app
        .inspector("order")
        .unwrap()
        .table
        .unwrap()
        .foreign_keys
        .is_empty());
    app.undo().unwrap();
    assert!(app.inspector("customer").is_ok());
}

#[test]
fn a_group_impact_counts_contents_and_outside_references() {
    let (app, _) = project();
    let impact = app.impact("sales").unwrap();
    assert_eq!(impact.contained_objects, 3);
    assert!(impact.references.is_empty(), "all references are inside");
}

#[test]
fn keys_foreign_keys_indexes_and_groups_are_editable() {
    let (app, _) = project();
    app.edit(EditRequest::AddIndex {
        table: "customer".into(),
        id: "ix_name".into(),
        fields: vec!["name".into()],
        unique: true,
        db_name: None,
    })
    .unwrap();
    app.edit(EditRequest::AddForeignKey {
        table: "order".into(),
        id: "fk2".into(),
        fields: vec!["buyer".into()],
        references: "customer".into(),
        references_fields: vec![],
        on_delete: Some("cascade".into()),
        on_update: None,
        db_name: None,
        create_missing: true,
    })
    .unwrap();
    app.edit(EditRequest::EditForeignKey {
        table: "order".into(),
        id: "fk2".into(),
        on_delete: None,
        on_update: Some("restrict".into()),
    })
    .unwrap();
    app.edit(EditRequest::SetPrimaryKey {
        table: "order".into(),
        fields: vec!["id".into(), "customer_id".into()],
    })
    .unwrap();
    // a composite key on the referenced Table would break the foreign keys
    let err = app
        .edit(EditRequest::SetPrimaryKey {
            table: "customer".into(),
            fields: vec!["id".into(), "name".into()],
        })
        .unwrap_err();
    assert_eq!(err.diagnostics[0].code, "KP0115");
    app.edit(EditRequest::AddGroup {
        id: Some("billing".into()),
        parent: Some("sales".into()),
        display_name: Some("Billing".into()),
    })
    .unwrap();
    app.edit(EditRequest::MoveObject {
        id: "order".into(),
        to: Some("billing".into()),
    })
    .unwrap();
    app.edit(EditRequest::EditGroup {
        id: "billing".into(),
        attrs: vec![attr("color", Some("blue")), attr("comment", Some("money"))],
    })
    .unwrap();
    let c = app.inspector("customer").unwrap();
    let t = c.table.as_ref().unwrap();
    assert!(t.indexes[0].unique);
    assert_eq!(t.primary_key, vec!["id"]);
    let o = app.inspector("order").unwrap();
    assert_eq!(
        o.table.as_ref().unwrap().primary_key,
        vec!["id", "customer_id"]
    );
    assert_eq!(o.group.as_deref(), Some("billing"));
    let fk = &o.table.as_ref().unwrap().foreign_keys[1];
    assert_eq!(
        (fk.on_delete.as_deref(), fk.on_update.as_deref()),
        (None, Some("restrict"))
    );
    let g = app.inspector("billing").unwrap();
    assert_eq!(g.color.as_deref(), Some("blue"));
    assert_eq!(g.comment.as_deref(), Some("money"));
    assert_eq!(g.group.as_deref(), Some("sales"));
    // a delete of a non-empty Group moves contents up by default
    app.edit(EditRequest::DeleteGroup {
        id: "billing".into(),
        delete_contents: false,
        remove_references: false,
    })
    .unwrap();
    assert_eq!(
        app.inspector("order").unwrap().group.as_deref(),
        Some("sales")
    );
}

#[test]
fn other_objects_have_kind_specific_attributes_and_enum_values() {
    let (app, _) = project();
    let v = app.inspector("recent").unwrap();
    let def = v.attrs.iter().find(|a| a.key == "definition").unwrap();
    assert_eq!(def.value.as_deref(), Some("select 1"));
    let dep = v.attrs.iter().find(|a| a.key == "depends_on").unwrap();
    assert_eq!(dep.value.as_deref(), Some("order"));
    app.edit(EditRequest::EditObject {
        id: "recent".into(),
        attrs: vec![
            attr("definition", Some("select 2")),
            attr("depends_on", Some("order, customer")),
        ],
    })
    .unwrap();
    app.edit(EditRequest::AddObject {
        kind: "enum".into(),
        group: Some("sales".into()),
        id: Some("status".into()),
        attrs: vec![attr("db_name", Some("Status"))],
        enum_values: vec!["open".into()],
    })
    .unwrap();
    app.edit(EditRequest::SetEnumValue {
        enum_id: "status".into(),
        key: "done".into(),
        value: Some("D".into()),
        display_name: None,
    })
    .unwrap();
    let e = app.inspector("status").unwrap();
    assert_eq!(e.enum_values.len(), 2);
    assert_eq!(e.enum_values[1].value, "D");
    app.edit(EditRequest::DeleteEnumValue {
        enum_id: "status".into(),
        key: "done".into(),
    })
    .unwrap();
    assert_eq!(app.inspector("status").unwrap().enum_values.len(), 1);
}

#[test]
fn markdown_comments_survive_edit_save_and_reload_byte_for_byte() {
    // trailing newline, unicode, CRLF, a fenced Mermaid block and raw HTML:
    // the stored text is whatever the author typed, never "cleaned".
    let comments = [
        "line one\n\nline two\n",
        "Zażółć gęślą jaźń 🚀 — naïve café\n",
        "crlf one\r\ncrlf two\r\n",
        "```mermaid\ngraph TD\n  A-->B\n```\n\n<script>alert(1)</script> <b>x</b>\n",
        "  leading spaces and 'quotes' and \"doubles\" and \\ backslash\t\n",
    ];
    for comment in comments {
        let (app, dir) = project();
        app.edit(EditRequest::EditObject {
            id: "customer".into(),
            attrs: vec![attr("comment", Some(comment))],
        })
        .unwrap();
        app.edit(EditRequest::EditField {
            table: "customer".into(),
            id: "name".into(),
            attrs: vec![attr("comment", Some(comment))],
        })
        .unwrap();
        app.edit(EditRequest::EditGroup {
            id: "sales".into(),
            attrs: vec![attr("comment", Some(comment))],
        })
        .unwrap();
        app.save().unwrap();

        let reopened = AppCore::new();
        reopened.open_project(Path::new(&dir)).unwrap();
        let t = reopened.inspector("customer").unwrap();
        assert_eq!(t.comment.as_deref(), Some(comment), "object");
        assert_eq!(field(&t, "name").comment.as_deref(), Some(comment), "field");
        let g = reopened.inspector("sales").unwrap();
        assert_eq!(g.comment.as_deref(), Some(comment), "group");
    }
}

#[test]
fn save_writes_only_changed_files_and_overwrite_needs_its_own_call() {
    let (app, dir) = project();
    let layout = dir.join("layouts");
    app.edit(EditRequest::EditObject {
        id: "customer".into(),
        attrs: vec![attr("display_name", Some("Client"))],
    })
    .unwrap();
    // someone else changes the file meanwhile
    let manifest = dir.join("kpdb.toml");
    let mut text = std::fs::read_to_string(&manifest).unwrap();
    text.push_str("\n# agent was here\n");
    std::fs::write(&manifest, &text).unwrap();
    assert_eq!(
        app.changed_on_disk().unwrap(),
        vec!["kpdb.toml".to_string()]
    );
    let err = app.save().unwrap_err();
    assert_eq!(err.diagnostics[0].code, "KP1502");
    assert!(app.summary().unwrap().status.dirty);
    let ev = app.save_overwriting().unwrap();
    assert!(!ev.status.dirty);
    let saved = std::fs::read_to_string(&manifest).unwrap();
    assert!(saved.contains("Client") && !saved.contains("agent was here"));
    assert!(!layout.exists(), "no Layout file was written");
}

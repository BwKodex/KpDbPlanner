//! Seam: the canvas editing gestures of `AppCore` (#35): bulk edits, moving
//! several nodes, dropping Tables into Groups, creating on the canvas and
//! the bulk-delete impact. Driven exactly as the IPC handlers do. Each
//! gesture is one undo step; a refused one changes nothing.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use kpdb_app::{AppCore, Attr, EditRequest, FieldTarget, NodeMove, ThemeName};

static N: AtomicU32 = AtomicU32::new(0);

const PROJECT: &str = r#"format_version = 1
name = "shop"

[groups.sales]
display_name = "Sales"

[groups.billing]
display_name = "Billing"

[tables.customer]
group = "sales"
primary_key = ["id"]

[tables.customer.fields.id]
type = "integer"

[tables.customer.fields.note]
type = "string"

[tables.order]
group = "sales"
primary_key = ["id"]

[tables.order.fields.id]
type = "integer"

[tables.order.fields.note]
type = "string"

[tables.order.fields.customer_id]
type = "integer"

[tables.order.foreign_keys.fk_customer]
fields = ["customer_id"]
references = "customer"

[tables.invoice]
group = "billing"

[tables.invoice.fields.id]
type = "integer"

[views.recent]
group = "sales"
definition = "select 1"
depends_on = ["order"]
"#;

fn project() -> AppCore {
    let dir: PathBuf = std::env::temp_dir().join(format!(
        "kpdb-gest-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::SeqCst)
    ));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("kpdb.toml"), PROJECT).unwrap();
    let app = AppCore::new();
    app.open_project(Path::new(&dir)).unwrap();
    app
}

fn mv(id: &str, x: f64, y: f64) -> NodeMove {
    NodeMove {
        id: id.into(),
        x,
        y,
    }
}

fn node(app: &AppCore, id: &str) -> kpdb_app::SceneNode {
    app.scene(ThemeName::Light)
        .unwrap()
        .nodes
        .into_iter()
        .find(|n| n.id == id)
        .unwrap()
}

fn comment(key: &str, v: &str) -> Attr {
    Attr {
        key: key.into(),
        value: Some(v.into()),
    }
}

#[test]
fn moving_several_nodes_is_one_undo_step() {
    let app = project();
    let a = (node(&app, "customer").rel_x, node(&app, "order").rel_x);
    app.move_nodes(
        &[mv("customer", 200.0, 40.0), mv("order", 400.0, 40.0)],
        true,
    )
    .unwrap();
    app.move_nodes(
        &[mv("customer", 240.0, 80.0), mv("order", 440.0, 80.0)],
        true,
    )
    .unwrap();
    app.end_drag().unwrap();
    assert_eq!(node(&app, "customer").rel_x, 240.0);
    assert_eq!(node(&app, "order").rel_x, 440.0);
    app.undo().unwrap();
    assert_eq!((node(&app, "customer").rel_x, node(&app, "order").rel_x), a);
    assert!(!app.summary().unwrap().status.can_undo);
}

#[test]
fn dropping_a_table_into_a_group_ends_the_drag_in_one_undo_step() {
    let app = project();
    let before = node(&app, "customer");
    app.move_node("customer", 300, 300, true).unwrap();
    let ev = app
        .drop_into_group(&[mv("customer", 320.0, 320.0)], Some("billing"))
        .unwrap();
    assert!(ev.changed_ids.contains(&"customer".to_string()));
    assert_eq!(
        app.summary()
            .unwrap()
            .objects
            .iter()
            .find(|o| o.id == "customer")
            .unwrap()
            .group
            .as_deref(),
        Some("billing")
    );
    assert_eq!(node(&app, "customer").parent.as_deref(), Some("billing"));
    app.end_drag().unwrap();
    app.undo().unwrap();
    let back = node(&app, "customer");
    assert_eq!(back.parent.as_deref(), Some("sales"));
    assert_eq!((back.x, back.y), (before.x, before.y));
    assert!(
        !app.summary().unwrap().status.can_undo,
        "drag and drop were one step"
    );
}

#[test]
fn dropping_out_of_a_group_moves_to_the_project_root() {
    let app = project();
    app.drop_into_group(&[mv("invoice", 900.0, 900.0)], None)
        .unwrap();
    assert_eq!(node(&app, "invoice").parent, None);
}

#[test]
fn dropping_into_something_that_is_not_a_group_is_refused_and_changes_nothing() {
    let app = project();
    let err = app
        .drop_into_group(&[mv("customer", 0.0, 0.0)], Some("order"))
        .unwrap_err();
    assert!(!err.diagnostics[0].message.is_empty());
    assert!(!app.summary().unwrap().status.dirty);
}

#[test]
fn creating_a_table_on_the_canvas_places_it_in_one_step() {
    let app = project();
    let ev = app.add_table_at(Some("billing"), 120, 80).unwrap();
    let id = ev.changed_ids[0].clone();
    let n = node(&app, &id);
    assert_eq!((n.rel_x, n.rel_y), (120.0, 80.0));
    assert_eq!(n.parent.as_deref(), Some("billing"));
    app.undo().unwrap();
    assert!(app
        .scene(ThemeName::Light)
        .unwrap()
        .nodes
        .iter()
        .all(|n| n.id != id));
    assert!(!app.summary().unwrap().status.can_undo);
}

#[test]
fn creating_a_group_on_the_canvas_places_it() {
    let app = project();
    let ev = app
        .add_group_at(Some("archive"), Some("sales"), 40, 40)
        .unwrap();
    assert_eq!(ev.changed_ids, vec!["archive".to_string()]);
    let n = node(&app, "archive");
    assert_eq!((n.rel_x, n.rel_y), (40.0, 40.0));
    assert_eq!(n.parent.as_deref(), Some("sales"));
}

#[test]
fn creating_a_group_with_a_taken_id_is_refused() {
    let app = project();
    let err = app.add_group_at(Some("sales"), None, 0, 0).unwrap_err();
    assert_eq!(err.diagnostics[0].code, "KP0602");
    assert!(!app.summary().unwrap().status.dirty);
}

#[test]
fn collapsing_several_groups_is_one_undo_step() {
    let app = project();
    app.set_collapsed_many(&["sales".to_string(), "billing".to_string()], true)
        .unwrap();
    assert!(node(&app, "sales").collapsed && node(&app, "billing").collapsed);
    app.undo().unwrap();
    assert!(!node(&app, "sales").collapsed && !node(&app, "billing").collapsed);
}

#[test]
fn bulk_set_a_property_is_one_undo_step() {
    let app = project();
    app.edit(EditRequest::BulkEditObjects {
        ids: vec!["customer".into(), "order".into(), "invoice".into()],
        attrs: vec![comment("comment", "reviewed")],
    })
    .unwrap();
    for id in ["customer", "order", "invoice"] {
        assert_eq!(
            app.inspector(id).unwrap().comment.as_deref(),
            Some("reviewed")
        );
    }
    app.undo().unwrap();
    assert_eq!(app.inspector("order").unwrap().comment, None);
    assert!(!app.summary().unwrap().status.can_undo);
}

#[test]
fn bulk_set_a_field_property_across_tables() {
    let app = project();
    app.edit(EditRequest::BulkEditFields {
        targets: vec![
            FieldTarget {
                table: "customer".into(),
                field: "note".into(),
            },
            FieldTarget {
                table: "order".into(),
                field: "note".into(),
            },
        ],
        attrs: vec![comment("comment", "free text")],
    })
    .unwrap();
    let t = app.inspector("order").unwrap().table.unwrap();
    assert_eq!(
        t.fields
            .iter()
            .find(|f| f.id == "note")
            .unwrap()
            .comment
            .as_deref(),
        Some("free text")
    );
}

#[test]
fn a_bulk_edit_with_one_bad_target_changes_nothing() {
    let app = project();
    let err = app
        .edit(EditRequest::BulkEditObjects {
            ids: vec!["customer".into(), "ghost".into()],
            attrs: vec![comment("comment", "x")],
        })
        .unwrap_err();
    assert!(!err.diagnostics.is_empty());
    assert!(!app.summary().unwrap().status.dirty);
}

#[test]
fn bulk_move_to_a_group_is_one_undo_step() {
    let app = project();
    app.edit(EditRequest::BulkMoveObjects {
        ids: vec!["customer".into(), "order".into()],
        to: Some("billing".into()),
    })
    .unwrap();
    assert_eq!(node(&app, "order").parent.as_deref(), Some("billing"));
    app.undo().unwrap();
    assert_eq!(node(&app, "order").parent.as_deref(), Some("sales"));
    assert_eq!(node(&app, "customer").parent.as_deref(), Some("sales"));
}

#[test]
fn bulk_delete_lists_what_still_references_the_selection() {
    let app = project();
    let impact = app
        .impact_many(&["customer".to_string(), "order".to_string()])
        .unwrap();
    // the foreign key from order to customer is inside the selection; the
    // view that depends on order is outside it
    let kinds: Vec<_> = impact
        .references
        .iter()
        .map(|r| (r.kind.as_str(), r.owner.as_str()))
        .collect();
    assert!(kinds.contains(&("view_dependency", "recent")), "{kinds:?}");
    assert!(!kinds.iter().any(|(k, _)| *k == "foreign_key"), "{kinds:?}");
}

#[test]
fn bulk_delete_is_refused_while_referenced_and_removes_them_once_confirmed() {
    let app = project();
    let err = app
        .edit(EditRequest::BulkDeleteObjects {
            ids: vec!["customer".into(), "order".into()],
            remove_references: false,
        })
        .unwrap_err();
    assert_eq!(err.diagnostics[0].code, "KP0800");
    assert!(!app.summary().unwrap().status.dirty);
    app.edit(EditRequest::BulkDeleteObjects {
        ids: vec!["customer".into(), "order".into()],
        remove_references: true,
    })
    .unwrap();
    assert!(app.inspector("customer").is_err() && app.inspector("order").is_err());
    app.undo().unwrap();
    assert!(app.inspector("customer").is_ok() && app.inspector("order").is_ok());
}

#[test]
fn an_empty_selection_is_refused_with_a_reason() {
    let app = project();
    let err = app.move_nodes(&[], false).unwrap_err();
    assert_eq!(err.diagnostics[0].code, "KP1670");
    let err = app.impact_many(&[]).unwrap_err();
    assert_eq!(err.diagnostics[0].code, "KP1670");
}

/// The canvas sends nothing while a Table is dragged and one `drop_into_group`
/// on release, so the drop has to land the Table exactly where the preview
/// showed it, whichever Group it leaves and enters.
#[test]
fn a_drop_with_no_earlier_move_lands_where_the_preview_showed_it_and_is_one_undo_step() {
    let app = project();
    let before = node(&app, "customer");
    let billing = node(&app, "billing");
    // drag by a whole number of grid cells that puts the Table inside Billing
    let grid = |v: f64| (v / 8.0).round() * 8.0;
    let (dx, dy) = (
        grid(billing.x + 40.0 - before.x),
        grid(billing.y + 56.0 - before.y),
    );
    let moved = mv("customer", before.rel_x + dx, before.rel_y + dy);

    app.drop_into_group(&[moved], Some("billing")).unwrap();
    app.end_drag().unwrap();

    let after = node(&app, "customer");
    assert_eq!(after.parent.as_deref(), Some("billing"));
    assert_eq!(
        (after.x, after.y),
        (before.x + dx, before.y + dy),
        "the Table is where the preview showed it"
    );
    app.undo().unwrap();
    let back = node(&app, "customer");
    assert_eq!(back.parent.as_deref(), Some("sales"));
    assert_eq!((back.x, back.y), (before.x, before.y));
    assert!(
        !app.summary().unwrap().status.can_undo,
        "the whole drop was one step"
    );
}

#[test]
fn a_plain_move_on_release_lands_at_the_snapped_pointer_position() {
    let app = project();
    let before = node(&app, "order");
    // a drag of (+43, +21) world units snaps to the grid, as the canvas does before sending
    let snap = |v: f64| (v / 8.0).round() * 8.0;
    let (x, y) = (snap(before.rel_x + 43.0), snap(before.rel_y + 21.0));
    app.move_node("order", x as i64, y as i64, false).unwrap();
    let after = node(&app, "order");
    assert_eq!((after.rel_x, after.rel_y), (x, y));
    assert_eq!(
        (after.x - before.x, after.y - before.y),
        (x - before.rel_x, y - before.rel_y)
    );
    app.undo().unwrap();
    assert_eq!(node(&app, "order").x, before.x);
}

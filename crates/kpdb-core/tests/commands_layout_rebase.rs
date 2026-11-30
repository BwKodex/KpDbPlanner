//! Seam: Object and Group moves made by the #25 commands keep the on-screen
//! position in every Layout (they call the Layout rebase hook of #26).

mod common;

use common::project;
use kpdb_core::command::{DeleteGroup, GroupContents, MoveObject, Session};

const MANIFEST: &str = include_str!("fixtures/layouts/kpdb.toml");
const MAIN: &str = include_str!("fixtures/layouts/layouts/main.toml");
const BILLING: &str = include_str!("fixtures/layouts/layouts/billing.toml");

fn fixture() -> std::path::PathBuf {
    project(&[
        ("kpdb.toml", MANIFEST),
        ("layouts/main.toml", MAIN),
        ("layouts/billing.toml", BILLING),
    ])
}

#[test]
fn moving_an_object_with_the_object_command_does_not_make_it_jump() {
    let dir = fixture();
    let mut s = Session::open(&dir).unwrap();
    let before = s.layout().nodes["customer"].clone();
    s.apply(&MoveObject {
        id: "customer".into(),
        to: Some("billing".into()),
    })
    .unwrap();
    let after = s.layout().nodes["customer"].clone();
    assert_eq!(after.parent.as_deref(), Some("billing"));
    assert_eq!((after.abs_x, after.abs_y), (before.abs_x, before.abs_y));
    assert!(s.layout().diagnostics.is_empty());
    assert!(s.undo().unwrap());
    assert_eq!(
        s.layout().nodes["customer"].parent.as_deref(),
        Some("sales")
    );
}

#[test]
fn deleting_a_group_keeps_the_children_where_they_were_on_screen() {
    let dir = fixture();
    let mut s = Session::open(&dir).unwrap();
    let eu = s.layout().nodes["eu"].clone();
    let customer = s.layout().nodes["customer"].clone();
    s.apply(&DeleteGroup {
        id: "sales".into(),
        contents: GroupContents::MoveToParent,
    })
    .unwrap();
    let l = s.layout();
    assert_eq!(
        (l.nodes["eu"].abs_x, l.nodes["eu"].abs_y),
        (eu.abs_x, eu.abs_y)
    );
    assert_eq!(
        (l.nodes["customer"].abs_x, l.nodes["customer"].abs_y),
        (customer.abs_x, customer.abs_y)
    );
    assert!(l.diagnostics.is_empty(), "{:?}", l.diagnostics);
}

#[test]
fn deleting_an_object_reports_the_layouts_that_still_place_it() {
    use kpdb_core::command::ReferenceKind;
    let dir = fixture();
    let s = Session::open(&dir).unwrap();
    let impact = s.impact("customer");
    assert!(
        impact.iter().any(|r| r.kind == ReferenceKind::Layout),
        "{impact:?}"
    );
}

/// Bulk moves resolve the Layout once per command, not once per Object
/// (ticket #53); the Objects still stay put on screen, including one that
/// has no stored position (auto-placed) and moves to the root.
#[test]
fn bulk_moving_objects_keeps_each_where_it_was_on_screen() {
    use kpdb_core::command::BulkMoveObjects;
    let dir = fixture();
    let mut s = Session::open(&dir).unwrap();
    let ids = ["customer", "order", "vat_rate", "settings"];
    let before: Vec<_> = ids.iter().map(|i| s.layout().nodes[*i].clone()).collect();
    s.apply(&BulkMoveObjects {
        ids: ids.iter().map(|s| s.to_string()).collect(),
        to: Some("billing".into()),
    })
    .unwrap();
    let l = s.layout();
    for (id, b) in ids.iter().zip(&before) {
        let n = &l.nodes[*id];
        assert_eq!(n.parent.as_deref(), Some("billing"), "{id}");
        assert_eq!((n.abs_x, n.abs_y), (b.abs_x, b.abs_y), "{id} jumped");
    }
    assert!(l.diagnostics.is_empty(), "{:?}", l.diagnostics);
    // the root as a target
    s.apply(&BulkMoveObjects {
        ids: vec!["customer".into(), "vat_rate".into()],
        to: None,
    })
    .unwrap();
    let l = s.layout();
    for (id, b) in [("customer", &before[0]), ("vat_rate", &before[2])] {
        assert_eq!(l.nodes[id].parent, None);
        assert_eq!((l.nodes[id].abs_x, l.nodes[id].abs_y), (b.abs_x, b.abs_y));
    }
}

/// The active Layout gets a position for a moved Object that had none.
#[test]
fn bulk_move_positions_unplaced_objects_in_the_active_layout() {
    use kpdb_core::command::BulkMoveObjects;
    let dir = fixture();
    let mut s = Session::open(&dir).unwrap();
    s.set_active_layout(Some("billing"));
    let ids = ["customer", "vat_rate"];
    let before: Vec<_> = ids.iter().map(|i| s.layout().nodes[*i].clone()).collect();
    s.apply(&BulkMoveObjects {
        ids: ids.iter().map(|s| s.to_string()).collect(),
        to: Some("billing".into()),
    })
    .unwrap();
    let l = s.layout();
    for (id, b) in ids.iter().zip(&before) {
        assert_eq!((l.nodes[*id].abs_x, l.nodes[*id].abs_y), (b.abs_x, b.abs_y));
        assert!(l.nodes[*id].stored, "{id} has an entry now");
    }
}

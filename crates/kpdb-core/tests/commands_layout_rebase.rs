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

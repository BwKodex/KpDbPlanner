//! Seam: `Batch` (several commands, one undo step) and `AddPlaced` (create
//! an Object or Group and give it a position in one step), the building
//! blocks of canvas gestures.

mod common;

use common::project;
use kpdb_core::command::{AddPlaced, AddTable, Batch, MoveNode, MoveObject, Session};

const MANIFEST: &str = include_str!("fixtures/layouts/kpdb.toml");
const MAIN: &str = include_str!("fixtures/layouts/layouts/main.toml");
const BILLING: &str = include_str!("fixtures/layouts/layouts/billing.toml");

fn session() -> Session {
    let dir = project(&[
        ("kpdb.toml", MANIFEST),
        ("layouts/main.toml", MAIN),
        ("layouts/billing.toml", BILLING),
    ]);
    let mut s = Session::open(&dir).unwrap();
    s.set_active_layout(Some("main"));
    s
}

fn at(s: &Session, id: &str) -> (i64, i64) {
    let n = &s.layout().nodes[id];
    (n.x as i64, n.y as i64)
}

#[test]
fn a_batch_of_moves_is_one_undo_step() {
    let mut s = session();
    let before = (at(&s, "customer"), at(&s, "order"));
    let batch = Batch {
        commands: vec![
            Box::new(MoveNode::new("main", "customer", 200, 200)),
            Box::new(MoveNode::new("main", "order", 400, 200)),
        ],
    };
    s.apply(&batch).unwrap();
    assert_eq!(at(&s, "customer").0, 200);
    assert_eq!(at(&s, "order").0, 400);
    assert!(s.undo().unwrap());
    assert_eq!((at(&s, "customer"), at(&s, "order")), before);
}

#[test]
fn a_batch_that_fails_changes_nothing() {
    let mut s = session();
    let before = at(&s, "customer");
    let batch = Batch {
        commands: vec![
            Box::new(MoveNode::new("main", "customer", 200, 200)),
            Box::new(MoveNode::new("main", "no_such_thing", 0, 0)),
        ],
    };
    assert!(s.apply(&batch).is_err());
    assert_eq!(at(&s, "customer"), before);
}

#[test]
fn dropping_into_a_group_keeps_the_dropped_position_on_screen() {
    let mut s = session();
    let old = s.layout().nodes["customer"].clone();
    let batch = Batch {
        commands: vec![
            Box::new(MoveNode::new("main", "customer", 520, 360)),
            Box::new(MoveObject {
                id: "customer".into(),
                to: Some("billing".into()),
            }),
        ],
    };
    // where the drop puts it on screen, computed by moving alone
    let mut probe = session();
    probe
        .apply(&MoveNode::new("main", "customer", 520, 360))
        .unwrap();
    let dropped = probe.layout().nodes["customer"].clone();

    s.apply(&batch).unwrap();
    let n = s.layout().nodes["customer"].clone();
    assert_eq!(n.parent.as_deref(), Some("billing"));
    assert_eq!((n.abs_x, n.abs_y), (dropped.abs_x, dropped.abs_y));
    assert!(s.layout().diagnostics.is_empty());
    assert!(s.undo().unwrap());
    let back = s.layout().nodes["customer"].clone();
    assert_eq!((back.abs_x, back.abs_y), (old.abs_x, old.abs_y));
    assert_eq!(back.parent, old.parent);
}

#[test]
fn add_placed_creates_and_positions_in_one_step() {
    let mut s = session();
    let cmd = AddPlaced::new(
        Box::new(AddTable {
            id: Some("fresh".into()),
            group: Some("sales".into()),
            ..Default::default()
        }),
        "main",
        Some("sales"),
        120,
        80,
    );
    let applied = s.apply(&cmd).unwrap();
    assert_eq!(applied.changed_ids, vec!["fresh".to_string()]);
    let n = s.layout().nodes["fresh"].clone();
    assert_eq!((n.x, n.y), (120, 80));
    assert_eq!(n.parent.as_deref(), Some("sales"));
    assert!(s.undo().unwrap());
    assert!(!s.layout().nodes.contains_key("fresh"));
}

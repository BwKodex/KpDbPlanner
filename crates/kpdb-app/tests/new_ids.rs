//! New Groups pick a free Id themselves, however many are added in a row.

mod common;

use kpdb_app::EditRequest;

const MANIFEST: &str = r##"format_version = 1

[groups.group]

[tables.group_2]

[tables.group_2.fields.id]
type = "integer"
"##;

fn add(app: &kpdb_app::AppCore) -> String {
    let ev = app
        .edit(EditRequest::AddGroup {
            id: None,
            parent: None,
            display_name: None,
        })
        .unwrap();
    ev.changed_ids[0].clone()
}

#[test]
fn adding_groups_in_a_row_counts_up_and_skips_taken_ids() {
    let e = common::env(MANIFEST, &[]);
    // `group` is a Group and `group_2` a Table: both are taken
    assert_eq!(add(&e.app), "group_3");
    assert_eq!(add(&e.app), "group_4");
    assert_eq!(add(&e.app), "group_5");
}

#[test]
fn a_group_added_on_the_canvas_gets_a_free_id_too() {
    let e = common::env(MANIFEST, &[]);
    let a = e.app.add_group_at(None, None, 10, 10).unwrap().changed_ids[0].clone();
    let b = e.app.add_group_at(None, None, 300, 10).unwrap().changed_ids[0].clone();
    assert_eq!((a.as_str(), b.as_str()), ("group_3", "group_4"));
}

#[test]
fn an_id_that_is_given_is_still_used_and_a_taken_one_is_refused() {
    let e = common::env(MANIFEST, &[]);
    let ev = e
        .app
        .edit(EditRequest::AddGroup {
            id: Some("sales".into()),
            parent: None,
            display_name: None,
        })
        .unwrap();
    assert_eq!(ev.changed_ids[0], "sales");
    let err = e
        .app
        .edit(EditRequest::AddGroup {
            id: Some("sales".into()),
            parent: None,
            display_name: None,
        })
        .unwrap_err();
    assert_eq!(err.diagnostics[0].code, "KP0602");
}

#[test]
fn adding_tables_in_a_row_also_gets_free_ids() {
    let e = common::env(MANIFEST, &[]);
    let add_table = || {
        e.app
            .edit(EditRequest::AddTable {
                group: None,
                id: None,
                db_name: None,
                display_name: None,
            })
            .unwrap()
            .changed_ids[0]
            .clone()
    };
    let (a, b, c) = (add_table(), add_table(), add_table());
    assert!(!a.is_empty() && a != b && b != c && a != c, "{a} {b} {c}");
    let t = e.app.add_table_at(None, 5, 5).unwrap().changed_ids[0].clone();
    assert!(![a, b, c].contains(&t));
}

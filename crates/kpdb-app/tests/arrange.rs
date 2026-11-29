//! Auto-arrange in the app (#50), driven through the command layer exactly
//! as the IPC handlers do, with real Sessions.

use std::path::{Path, PathBuf};

use kpdb_app::{AppCore, ArrangeRequest, ThemeName};
use kpdb_bench::Shape;

fn open(name: &str) -> (AppCore, PathBuf) {
    let dir = std::env::temp_dir().join(format!("kpdb-arrange-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    kpdb_bench::generate(&Shape::small(false), &dir).unwrap();
    let app = AppCore::new();
    app.open_project(Path::new(&dir)).expect("opens");
    (app, dir)
}

/// Every drawn node's absolute box origin, by Id.
fn boxes(app: &AppCore) -> Vec<(String, i64, i64)> {
    let mut v: Vec<_> = app
        .scene(ThemeName::Light)
        .unwrap()
        .nodes
        .iter()
        .map(|n| (n.id.clone(), n.x as i64, n.y as i64))
        .collect();
    v.sort();
    v
}

fn whole() -> ArrangeRequest {
    ArrangeRequest {
        group: None,
        keep_existing: false,
    }
}

#[test]
fn arranging_the_whole_project_is_one_undo_step_that_restores_placements() {
    let (app, _dir) = open("whole");
    let before = boxes(&app);
    let out = app.arrange(&whole(), &|_| {}).unwrap();
    assert_eq!(out.status, "applied");
    assert!(out.entries > 60, "Tables and Groups were written");
    assert_ne!(boxes(&app), before, "placements changed");
    assert!(out.event.unwrap().status.can_undo);
    app.undo().unwrap();
    assert_eq!(boxes(&app), before, "one undo restores every placement");
    assert!(
        !app.summary().unwrap().status.dirty,
        "back to the saved state"
    );
}

#[test]
fn a_result_computed_against_changed_state_is_discarded_with_a_notice() {
    let (app, _dir) = open("stale");
    let moved = std::cell::RefCell::new(None);
    let out = app
        .arrange(&whole(), &|_| {
            // The user drags a Table while the arrangement runs (the lock
            // is free then, as it is for the real UI).
            if moved.borrow().is_none() {
                app.move_node("t0000", 7, 9, false).unwrap();
                *moved.borrow_mut() = Some(boxes(&app));
            }
        })
        .unwrap();
    assert_eq!(out.status, "stale");
    assert_eq!(out.entries, 0);
    assert!(out.event.is_none());
    assert!(out.notice.unwrap().contains("changed"));
    assert_eq!(
        Some(boxes(&app)),
        moved.into_inner(),
        "only the user's own move is in the Layout"
    );
}

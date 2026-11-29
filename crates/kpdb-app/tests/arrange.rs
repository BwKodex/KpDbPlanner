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
fn the_undo_step_survives_a_save() {
    let (app, _dir) = open("save");
    let before = boxes(&app);
    app.arrange(&whole(), &|_| {}).unwrap();
    app.save().unwrap();
    assert!(app.summary().unwrap().status.can_undo);
    app.undo().unwrap();
    assert_eq!(boxes(&app), before);
}

#[test]
fn the_app_stays_usable_while_a_background_arrangement_runs() {
    let (app, _dir) = open("thread");
    let started = std::sync::atomic::AtomicBool::new(false);
    std::thread::scope(|sc| {
        let job = sc.spawn(|| {
            app.arrange(&whole(), &|_| {
                started.store(true, std::sync::atomic::Ordering::SeqCst);
                std::thread::sleep(std::time::Duration::from_millis(5));
            })
            .unwrap()
        });
        while !started.load(std::sync::atomic::Ordering::SeqCst) {
            std::thread::yield_now();
        }
        // Commands on the main thread are answered, not blocked.
        assert!(app.scene(ThemeName::Light).is_ok());
        app.cancel_arrange();
        assert_eq!(job.join().unwrap().status, "cancelled");
    });
}

#[test]
fn keep_existing_leaves_placed_nodes_alone() {
    let (app, _dir) = open("keep");
    let before = boxes(&app);
    let out = app
        .arrange(
            &ArrangeRequest {
                group: None,
                keep_existing: true,
            },
            &|_| {},
        )
        .unwrap();
    assert_eq!(out.status, "applied");
    // The generated Layout leaves a few nodes unplaced; only those move.
    assert!(out.entries > 0 && out.entries < 10, "{}", out.entries);
    let after = boxes(&app);
    let moved = before.iter().zip(&after).filter(|(a, b)| a != b).count();
    assert!(moved <= out.entries as usize, "{moved} moved");
    let full = app.arrange(&whole(), &|_| {}).unwrap();
    assert!(
        full.entries > 60,
        "without keep-existing everything is placed"
    );
}

#[test]
fn a_group_subtree_keeps_its_top_left_and_reports_siblings_it_now_overlaps() {
    let (app, _dir) = open("group");
    let scene = app.scene(ThemeName::Light).unwrap();
    let g00 = scene.nodes.iter().find(|n| n.id == "g00").unwrap();
    let (gx, gy) = (g00.x, g00.y);
    // Put a sibling Group right on top of g00, so the overlap is certain.
    app.move_node(
        "g01",
        g00.anchor_x as i64 + 1,
        g00.anchor_y as i64 + 1,
        false,
    )
    .unwrap();
    let outside: Vec<_> = boxes(&app)
        .into_iter()
        .filter(|(id, _, _)| !id.starts_with("g00") && !id.starts_with("t00"))
        .filter(|(id, _, _)| {
            // Tables of g00 are named by their own Ids; keep only Groups of
            // other branches and their contents via parentage instead.
            id.starts_with('g')
        })
        .collect();
    let out = app
        .arrange(
            &ArrangeRequest {
                group: Some("g00".into()),
                keep_existing: false,
            },
            &|_| {},
        )
        .unwrap();
    assert_eq!(out.status, "applied");
    let after = app.scene(ThemeName::Light).unwrap();
    let g = after.nodes.iter().find(|n| n.id == "g00").unwrap();
    assert_eq!((g.x, g.y), (gx, gy), "the Group's box top-left stays put");
    for (id, x, y) in outside {
        if !id.starts_with("g00") {
            let n = after.nodes.iter().find(|n| n.id == id).unwrap();
            assert_eq!(
                (n.x as i64, n.y as i64),
                (x, y),
                "{id} is outside the subtree"
            );
        }
    }
    assert!(
        out.overlaps.contains(&"g01".to_string()),
        "{:?}",
        out.overlaps
    );
    assert_eq!(out.parent, None, "g00 is top level");

    // A nested Group reports its parent, which is what the user can arrange.
    let out = app
        .arrange(
            &ArrangeRequest {
                group: Some("g00_s0".into()),
                keep_existing: false,
            },
            &|_| {},
        )
        .unwrap();
    assert_eq!(out.parent.as_deref(), Some("g00"));
}

#[test]
fn cancelling_stops_the_run_and_leaves_the_layout_untouched() {
    let (app, _dir) = open("cancel");
    let before = boxes(&app);
    let out = app.arrange(&whole(), &|_| app.cancel_arrange()).unwrap();
    assert_eq!(out.status, "cancelled");
    assert!(out.event.is_none());
    assert_eq!(boxes(&app), before);
    let s = app.summary().unwrap().status;
    assert!(!s.dirty && !s.can_undo, "nothing was written");
    // The next run is not affected by the earlier cancel.
    assert_eq!(app.arrange(&whole(), &|_| {}).unwrap().status, "applied");
}

#[test]
fn only_one_arrangement_runs_at_a_time() {
    let (app, _dir) = open("busy");
    let err = std::cell::RefCell::new(None);
    app.arrange(&whole(), &|_| {
        if err.borrow().is_none() {
            *err.borrow_mut() = app.arrange(&whole(), &|_| {}).err();
        }
    })
    .unwrap();
    assert_eq!(err.into_inner().unwrap().diagnostics[0].code, "KP1690");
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

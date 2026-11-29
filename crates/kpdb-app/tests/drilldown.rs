//! Drill-down view (#34): one Group's children in canvas reading order with
//! breadcrumbs, and the per-Project view choice kept in app settings only.

use std::path::{Path, PathBuf};

use kpdb_app::settings::Settings;
use kpdb_app::{AppCore, ViewMode};
use kpdb_bench::Shape;

fn fixture(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("kpdb-drill-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    kpdb_bench::generate(&Shape::small(false), &dir).unwrap();
    dir
}

fn settings_file(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!(
        "kpdb-drill-{name}-{}-settings.json",
        std::process::id()
    ))
}

fn open(name: &str) -> (AppCore, PathBuf) {
    let dir = fixture(name);
    let settings_path = settings_file(name);
    let _ = std::fs::remove_file(&settings_path);
    let app = AppCore::with_settings(Settings::open(&settings_path));
    app.open_project(Path::new(&dir)).expect("opens");
    (app, dir)
}

#[test]
fn the_root_drill_down_lists_top_level_groups_with_no_breadcrumb_trail() {
    let (app, _dir) = open("root");
    let d = app.drill_down(None).unwrap();
    assert_eq!(d.group, None);
    assert!(d.crumbs.is_empty());
    let ids: Vec<_> = d.items.iter().map(|i| i.id.as_str()).collect();
    assert!(ids.contains(&"g00"), "{ids:?}");
    assert!(d.items.iter().any(|i| i.kind == "group"));
}

#[test]
fn entering_a_group_gives_breadcrumbs_and_its_children_in_reading_order() {
    let (app, _dir) = open("enter");
    let d = app.drill_down(Some("g00_s0")).unwrap();
    let trail: Vec<_> = d.crumbs.iter().map(|c| c.id.as_str()).collect();
    assert_eq!(trail, ["g00", "g00_s0"]);
    assert!(d.items.iter().any(|i| i.id == "t0000"));
    // reading order = the canvas's boxes, top to bottom then left to right
    let scene = app.scene(kpdb_app::ThemeName::Light).unwrap();
    let pos = |id: &str| {
        let n = scene.nodes.iter().find(|n| n.id == id).unwrap();
        (n.y, n.x)
    };
    let ps: Vec<_> = d.items.iter().map(|i| pos(&i.id)).collect();
    assert!(ps.windows(2).all(|w| w[0] <= w[1]), "{ps:?}");
}

#[test]
fn moving_a_table_above_another_changes_the_reading_order() {
    let (app, _dir) = open("order");
    let before = app.drill_down(Some("g00_s0")).unwrap();
    let last = before.items.last().unwrap().id.clone();
    assert_ne!(before.items[0].id, last);
    app.move_node(&last, -5000, -5000, false).unwrap();
    let after = app.drill_down(Some("g00_s0")).unwrap();
    assert_eq!(after.items[0].id, last);
}

fn tree_snapshot(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() {
                stack.push(p);
            } else {
                out.push((p.clone(), std::fs::read(&p).unwrap()));
            }
        }
    }
    out.sort();
    out
}

#[test]
fn the_view_defaults_to_canvas_and_is_remembered_per_project_in_app_settings_only() {
    let dir = fixture("mode");
    let other = fixture("mode-other");
    let settings_path = settings_file("mode");
    let _ = std::fs::remove_file(&settings_path);
    let app = AppCore::with_settings(Settings::open(&settings_path));
    app.open_project(&dir).unwrap();
    assert_eq!(app.view_mode().unwrap(), ViewMode::Canvas);
    let files = tree_snapshot(&dir);
    app.set_view_mode(ViewMode::Drilldown).unwrap();
    assert_eq!(app.view_mode().unwrap(), ViewMode::Drilldown);
    assert!(!app.drill_down(None).is_err());
    // not an edit: nothing unsaved, nothing to undo, no Project file touched
    let summary = app.summary().unwrap();
    assert!(!summary.status.dirty && !summary.status.can_undo);
    assert_eq!(tree_snapshot(&dir), files);
    // another Project is unaffected; a new session (same settings file) remembers
    app.open_project(&other).unwrap();
    assert_eq!(app.view_mode().unwrap(), ViewMode::Canvas);
    let again = AppCore::with_settings(Settings::open(&settings_path));
    again.open_project(&dir).unwrap();
    assert_eq!(again.view_mode().unwrap(), ViewMode::Drilldown);
    again.set_view_mode(ViewMode::Canvas).unwrap();
    assert_eq!(again.view_mode().unwrap(), ViewMode::Canvas);
}

#[test]
fn view_mode_needs_an_open_project() {
    let app = AppCore::with_settings(Settings::open(&settings_file("none")));
    assert_eq!(app.view_mode().unwrap_err().diagnostics[0].code, "KP1500");
}

#[test]
fn hidden_nodes_are_left_out_and_unknown_groups_are_refused() {
    let (app, _dir) = open("hidden");
    app.set_hidden(&["t0000"], true).unwrap();
    let d = app.drill_down(Some("g00_s0")).unwrap();
    assert!(d.items.iter().all(|i| i.id != "t0000"));
    let err = app.drill_down(Some("t0001")).unwrap_err();
    assert_eq!(err.diagnostics[0].code, "KP1650");
    let err = app.drill_down(Some("nope")).unwrap_err();
    assert_eq!(err.diagnostics[0].code, "KP1650");
}

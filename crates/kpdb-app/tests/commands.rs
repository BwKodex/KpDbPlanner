//! The command layer is the seam the Tauri shell and every later UI ticket
//! build on: tests here drive it exactly as the IPC handlers do.

use std::path::{Path, PathBuf};

use kpdb_app::{AppCore, ThemeName};
use kpdb_bench::Shape;

fn fixture(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("kpdb-app-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    kpdb_bench::generate(&Shape::small(false), &dir).unwrap();
    dir
}

fn open(name: &str) -> (AppCore, PathBuf, kpdb_app::ProjectSummary) {
    let dir = fixture(name);
    let app = AppCore::new();
    let summary = app.open_project(Path::new(&dir)).expect("opens");
    (app, dir, summary)
}

#[test]
fn opening_a_project_returns_the_group_tree_and_a_header_per_object() {
    let (_app, _dir, s) = open("summary");
    assert_eq!(s.groups.len(), 3, "three top-level Groups");
    assert_eq!(s.groups[0].id, "g00");
    assert_eq!(s.groups[0].children.len(), 4, "each has four sub-Groups");
    let t = s.objects.iter().find(|o| o.id == "t0000").expect("t0000");
    assert_eq!(t.kind, "table");
    assert_eq!(t.display_name, "Table 0");
    assert_eq!(t.field_count, Some(6));
    assert_eq!(t.group.as_deref(), Some("g00_s0"));
    assert!(!s.status.dirty);
}

#[test]
fn commands_without_an_open_project_are_refused_with_a_code() {
    let app = AppCore::new();
    let err = app.summary().unwrap_err();
    assert_eq!(err.diagnostics[0].code, "KP1500");
    let err = app
        .open_project(Path::new("/definitely/not/here"))
        .unwrap_err();
    assert!(!err.diagnostics.is_empty());
}

#[test]
fn scene_has_visible_groups_and_tables_with_theme_colours() {
    let dir = fixture("scene");
    let mut s = kpdb_core::command::Session::open(&dir).unwrap();
    s.apply(&kpdb_core::command::SetGroupColor::new(
        "g00",
        Some("blue"),
    ))
    .unwrap();
    s.save().unwrap();
    let app = AppCore::new();
    app.open_project(&dir).unwrap();
    let dark = app.scene(ThemeName::Dark).unwrap();
    let light = app.scene(ThemeName::Light).unwrap();
    assert_eq!(dark.layout.as_deref(), Some("main"));
    let tables = dark.nodes.iter().filter(|n| n.kind == "table").count();
    let groups = dark.nodes.iter().filter(|n| n.kind == "group").count();
    assert_eq!((tables, groups), (60, 15));
    let t = dark.nodes.iter().find(|n| n.id == "t0000").unwrap();
    assert!(t.w > 0.0 && t.h > 0.0);
    assert_eq!(t.label, "Table 0");
    // parents come before children
    let pos = |id: &str| dark.nodes.iter().position(|n| n.id == id).unwrap();
    assert!(pos("g00") < pos("g00_s0") && pos("g00_s0") < pos("t0000"));
    assert_eq!(dark.label_color, "#f0f6fc");
    assert_eq!(light.label_color, "#1f2328");
    let fill = |s: &kpdb_app::Scene| {
        s.nodes
            .iter()
            .find(|n| n.id == "g00")
            .unwrap()
            .fill
            .clone()
    };
    assert_ne!(fill(&dark), fill(&light), "fills are mixed per theme");
    let g = dark.nodes.iter().find(|n| n.id == "g00").unwrap();
    assert_eq!(g.table_count, Some(20));
}

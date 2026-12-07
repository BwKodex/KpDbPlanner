//! The command layer is the seam the Tauri shell and every later UI ticket
//! build on: tests here drive it exactly as the IPC handlers do.

mod common;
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
fn details_load_on_demand_for_a_table_and_unknown_ids_are_refused() {
    let (app, _dir, _s) = open("details");
    let d = app.object_details("t0001").unwrap();
    assert_eq!(d.header.id, "t0001");
    assert_eq!(d.fields.len(), 6);
    assert!(d.fields[0].primary_key && d.fields[0].identity);
    assert!(!d.fields[0].nullable);
    let err = app.object_details("nope").unwrap_err();
    assert_eq!(err.diagnostics[0].code, "KP1501");
}

fn pos(app: &AppCore, id: &str) -> (f64, f64) {
    let s = app.scene(ThemeName::Light).unwrap();
    let n = s.nodes.iter().find(|n| n.id == id).unwrap();
    (n.x, n.y)
}

#[test]
fn a_drag_is_one_undo_step_and_every_change_reports_changed_ids() {
    let (app, _dir, _s) = open("drag");
    let before = pos(&app, "t0000");
    let mut revision = 0;
    for dx in [8, 16, 24] {
        let ev = app.move_node("t0000", dx, 40, true).unwrap();
        assert_eq!(ev.changed_ids, vec!["t0000".to_string()]);
        assert!(!ev.reset);
        assert!(ev.status.dirty && ev.status.can_undo);
        assert!(ev.revision > revision, "revisions only grow");
        revision = ev.revision;
    }
    assert_ne!(pos(&app, "t0000"), before);
    let ev = app.undo().unwrap();
    assert!(ev.reset, "undo does not know the Ids, so it resets");
    assert_eq!(pos(&app, "t0000"), before, "one undo undoes the whole drag");
    assert!(!ev.status.can_undo && ev.status.can_redo);
    app.redo().unwrap();
    assert_ne!(pos(&app, "t0000"), before);
}

#[test]
fn collapsing_hides_contents_and_saving_clears_dirty() {
    let (app, dir, _s) = open("collapse");
    let ev = app.set_collapsed("g00_s0", true).unwrap();
    assert_eq!(ev.changed_ids, vec!["g00_s0".to_string()]);
    let s = app.scene(ThemeName::Dark).unwrap();
    assert!(s.nodes.iter().any(|n| n.id == "g00_s0" && n.collapsed));
    assert!(!s.nodes.iter().any(|n| n.id == "t0000"), "contents hidden");
    let ev = app.save().unwrap();
    assert!(!ev.status.dirty);
    let layout = std::fs::read_to_string(dir.join("layouts/main.toml")).unwrap();
    assert!(layout.contains("collapsed = true"));
}

#[test]
fn unknown_ids_are_rejected_and_change_nothing() {
    let (app, _dir, _s) = open("reject");
    let err = app.move_node("nope", 8, 8, false).unwrap_err();
    assert!(!err.diagnostics.is_empty());
    assert!(!app.summary().unwrap().status.dirty);
}

#[test]
fn diagnostics_are_current_and_the_core_can_be_shared_with_the_shell() {
    fn shareable<T: Send + Sync + 'static>() {}
    shareable::<AppCore>();
    let dir = fixture("diag");
    // break a reference: the Project still opens, with an error to show
    let manifest = dir.join("kpdb.toml");
    let text = std::fs::read_to_string(&manifest).unwrap();
    std::fs::write(
        &manifest,
        format!("{text}\n[tables.broken]\ngroup = \"missing\"\n"),
    )
    .unwrap();
    let app = AppCore::new();
    let s = app.open_project(&dir).unwrap();
    let diags = app.diagnostics().unwrap();
    assert!(!diags.is_empty());
    assert_eq!(
        s.status.errors as usize,
        diags.iter().filter(|d| d.severity == "error").count()
    );
}

#[test]
fn scene_has_visible_groups_and_tables_with_theme_colours() {
    let dir = fixture("scene");
    let mut s = kpdb_core::command::Session::open(&dir).unwrap();
    s.apply(&kpdb_core::command::SetGroupColor::new("g00", Some("blue")))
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
    let fill = |s: &kpdb_app::Scene| s.nodes.iter().find(|n| n.id == "g00").unwrap().fill.clone();
    assert_ne!(fill(&dark), fill(&light), "fills are mixed per theme");
    let g = dark.nodes.iter().find(|n| n.id == "g00").unwrap();
    assert_eq!(g.table_count, Some(20));
}

#[test]
fn storage_can_be_switched_between_single_and_split_keeping_unsaved_edits() {
    let manifest = "format_version = 1\n\n[groups.sales]\n\n[tables.order]\ngroup = \"sales\"\n\n[tables.order.fields.id]\ntype = \"integer\"\n";
    let e = common::env(manifest, &[]);
    assert_eq!(e.app.storage().unwrap(), "single");
    // an unsaved edit survives the conversion
    e.app
        .edit(kpdb_app::EditRequest::EditObject {
            id: "order".into(),
            attrs: vec![kpdb_app::Attr {
                key: "display_name".into(),
                value: Some("Orders".into()),
            }],
        })
        .unwrap();
    let ev = e.app.set_storage("split").unwrap();
    assert!(ev.reset && !ev.status.dirty);
    assert_eq!(e.app.storage().unwrap(), "split");
    assert!(e.project.join("sales").join("group.toml").exists());
    assert_eq!(e.app.inspector("order").unwrap().display_name, "Orders");
    assert!(e.app.set_storage("split").is_err(), "already split");
    e.app.set_storage("single").unwrap();
    assert_eq!(e.app.storage().unwrap(), "single");
    assert!(!e.project.join("sales").exists());
    assert!(e.app.set_storage("both").is_err());
}

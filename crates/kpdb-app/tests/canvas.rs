//! Canvas interaction commands (ticket #30): the scene carries what dragging
//! and drawing need, and collapse / hide / move write the expected Layout
//! entries and undo cleanly. Driven through [`AppCore`] like the IPC handlers.

use std::path::{Path, PathBuf};

use kpdb_app::{AppCore, Scene, SceneNode, ThemeName};
use kpdb_bench::Shape;

fn fixture(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("kpdb-canvas-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    kpdb_bench::generate(&Shape::small(false), &dir).unwrap();
    dir
}

fn open(name: &str) -> (AppCore, PathBuf) {
    let dir = fixture(name);
    let app = AppCore::new();
    app.open_project(Path::new(&dir)).expect("opens");
    (app, dir)
}

fn scene(app: &AppCore) -> Scene {
    app.scene(ThemeName::Light).unwrap()
}

fn node(s: &Scene, id: &str) -> SceneNode {
    s.nodes.iter().find(|n| n.id == id).unwrap().clone()
}

#[test]
fn scene_nodes_carry_their_anchor_so_the_canvas_can_drag_relative_to_the_parent() {
    let (app, _dir) = open("anchor");
    let s = scene(&app);
    let (g, sub, t) = (node(&s, "g00"), node(&s, "g00_s0"), node(&s, "t0000"));
    assert_eq!(t.anchor_x - sub.anchor_x, t.rel_x);
    assert_eq!(t.anchor_y - sub.anchor_y, t.rel_y);
    assert_eq!(sub.anchor_x - g.anchor_x, sub.rel_x);
    assert_eq!(
        (t.anchor_x, t.anchor_y),
        (t.x, t.y),
        "a Table's anchor is its top-left"
    );
    // moving to the same relative spot changes nothing on screen
    app.move_node("t0000", t.rel_x as i64, t.rel_y as i64, false)
        .unwrap();
    let n = node(&scene(&app), "t0000");
    assert_eq!((n.x, n.y), (t.x, t.y));
}

#[test]
fn dragging_a_group_header_moves_all_contents_by_one_layout_entry() {
    let (app, dir) = open("groupdrag");
    let before = scene(&app);
    let g = node(&before, "g00");
    let (rx, ry) = (g.rel_x as i64, g.rel_y as i64);
    let file = dir.join("layouts/main.toml");
    // The first move in a Layout pins whatever auto-placement would shift (the
    // few Objects that have no entry yet), once. Take that out of the picture:
    // what a drag costs afterwards is what is checked.
    app.move_node("g00", rx, ry, false).unwrap();
    app.save().unwrap();
    let text0 = std::fs::read_to_string(&file).unwrap();
    for step in 1..=3 {
        app.move_node("g00", rx + 8 * step, ry + 16 * step, true)
            .unwrap();
    }
    app.save().unwrap();
    let text1 = std::fs::read_to_string(&file).unwrap();
    let changed = text0
        .lines()
        .zip(text1.lines())
        .filter(|(a, b)| a != b)
        .count();
    assert_eq!(text0.lines().count(), text1.lines().count());
    assert!(changed <= 2, "x and y of one entry only, got {changed}");
    let after = scene(&app);
    // auto-placed Objects (views, ...) follow the packed bounds; only stored positions are compared
    for n in before
        .nodes
        .iter()
        .filter(|n| n.kind == "group" || n.kind == "table")
    {
        let a = node(&after, &n.id);
        let inside = n.id.starts_with("g00") || is_inside(&before, n, "g00");
        let want = if inside { (24.0, 48.0) } else { (0.0, 0.0) };
        assert_eq!((a.x - n.x, a.y - n.y), want, "{}", n.id);
    }
    app.undo().unwrap();
    assert_eq!(node(&scene(&app), "t0000").x, node(&before, "t0000").x);
}

#[test]
fn hiding_a_group_removes_it_lists_it_for_unhiding_and_is_undoable() {
    let (app, dir) = open("hide");
    let ev = app.set_hidden(&["g01"], true).unwrap();
    assert_eq!(ev.changed_ids, vec!["g01".to_string()]);
    let s = scene(&app);
    assert!(!s.nodes.iter().any(|n| n.id == "g01" || n.id == "g01_s0"));
    assert_eq!(s.hidden.len(), 1, "only the hidden Group itself is listed");
    assert_eq!(
        (s.hidden[0].id.as_str(), s.hidden[0].kind.as_str()),
        ("g01", "group")
    );
    assert!(!s.hidden[0].label.is_empty());
    app.save().unwrap();
    let text = std::fs::read_to_string(dir.join("layouts/main.toml")).unwrap();
    assert!(text.contains("hidden = true"));
    // unhide is a command too, and undo also restores
    app.set_hidden(&["g01"], false).unwrap();
    let s = scene(&app);
    assert!(s.nodes.iter().any(|n| n.id == "g01") && s.hidden.is_empty());
    app.undo().unwrap();
    assert_eq!(scene(&app).hidden.len(), 1);
    app.undo().unwrap();
    assert!(scene(&app).hidden.is_empty());
}

#[test]
fn hiding_an_unknown_id_is_refused() {
    let (app, _dir) = open("hide-unknown");
    assert!(app.set_hidden(&["nope"], true).is_err());
}

#[test]
fn a_collapsed_group_tile_has_counts_and_a_contents_preview() {
    let (app, _dir) = open("tile");
    app.set_collapsed("g00", true).unwrap();
    let s = scene(&app);
    let g = node(&s, "g00");
    assert!(g.collapsed);
    assert_eq!(g.table_count, Some(20));
    assert_eq!(g.group_count, Some(4), "direct sub-Groups");
    assert!(
        g.object_count.unwrap() >= 20,
        "all Objects inside, any kind"
    );
    assert!(g.preview.len() == 4, "a handful of names: {:?}", g.preview);
    assert!(g.preview.iter().all(|p| !p.is_empty()));
    // only collapsed Groups carry a preview
    assert!(node(&s, "g01").preview.is_empty());
}

#[test]
fn links_come_from_foreign_keys_view_dependencies_and_triggers() {
    let (app, _dir) = open("links");
    let s = scene(&app);
    let kinds: std::collections::BTreeSet<&str> = s.links.iter().map(|l| l.kind.as_str()).collect();
    assert!(kinds.contains("fk"), "{kinds:?}");
    assert!(kinds.contains("view"), "{kinds:?}");
    assert!(kinds.contains("trigger"), "{kinds:?}");
    let fk = s.links.iter().find(|l| l.kind == "fk").unwrap();
    // an FK points from the referencing Table to the referenced one
    let d = app.object_details(&fk.from).unwrap();
    assert_eq!(d.header.kind, "table");
    assert!(s
        .links
        .iter()
        .all(|l| s.nodes.iter().any(|n| n.id == l.from) && s.nodes.iter().any(|n| n.id == l.to)));
    // links to things that are not drawn are left out
    app.set_hidden(&["g00"], true).unwrap();
    let s = scene(&app);
    assert!(s
        .links
        .iter()
        .all(|l| s.nodes.iter().any(|n| n.id == l.from) && s.nodes.iter().any(|n| n.id == l.to)));
    assert!(s.links.len() < 1000);
}

#[test]
fn collapsing_a_group_redirects_the_links_of_its_objects_to_the_group() {
    let (app, _dir) = open("collapse-links");
    app.set_collapsed("g00", true).unwrap();
    let s = scene(&app);
    let drawn = |id: &str| s.nodes.iter().any(|n| n.id == id);
    let mut redirected = 0;
    for l in &s.links {
        let (a, b) = (
            l.from_box.as_deref().unwrap_or(&l.from),
            l.to_box.as_deref().unwrap_or(&l.to),
        );
        assert!(drawn(a) && drawn(b), "{l:?} ends on a drawn box");
        assert_ne!(a, b, "no line from a Group to itself");
        if l.from_box.is_some() || l.to_box.is_some() {
            redirected += 1;
        }
    }
    assert!(
        redirected > 0,
        "some links cross the collapsed Group's edge"
    );
    assert!(s
        .links
        .iter()
        .any(|l| l.from_box.as_deref() == Some("g00") || l.to_box.as_deref() == Some("g00")));
}

#[test]
fn field_rows_load_for_many_tables_at_once_skipping_unknown_ids() {
    let (app, _dir) = open("fields");
    let ids = ["t0000".to_string(), "t0001".to_string(), "nope".to_string()];
    let rows = app.table_fields(&ids).unwrap();
    assert_eq!(rows.len(), 2, "unknown Ids are skipped, not fatal");
    assert_eq!(rows[0].id, "t0000");
    assert_eq!(rows[0].fields.len(), 6);
    assert!(rows[0].fields[0].primary_key);
    assert!(AppCore::new().table_fields(&ids).is_err());
}

#[test]
fn positions_snap_to_the_8_unit_grid() {
    let (app, _dir) = open("snap");
    app.move_node("t0000", 13, laid(&app, "t0000").1 as i64 + 3, false)
        .unwrap();
    let n = node(&scene(&app), "t0000");
    assert_eq!(n.rel_x, 16.0);
    assert_eq!(n.rel_y % 8.0, 0.0);
}

fn laid(app: &AppCore, id: &str) -> (f64, f64) {
    let n = node(&scene(app), id);
    (n.rel_x, n.rel_y)
}

#[test]
fn ending_a_drag_makes_the_next_drag_of_the_same_node_its_own_undo_step() {
    let (app, _dir) = open("enddrag");
    let start = laid(&app, "t0000");
    app.move_node("t0000", 80, 80, true).unwrap();
    app.move_node("t0000", 96, 96, true).unwrap();
    app.end_drag().unwrap();
    app.move_node("t0000", 160, 160, true).unwrap();
    app.move_node("t0000", 176, 176, true).unwrap();
    app.end_drag().unwrap();
    assert_eq!(laid(&app, "t0000"), (176.0, 176.0));
    app.undo().unwrap();
    assert_eq!(laid(&app, "t0000"), (96.0, 96.0), "second drag only");
    app.undo().unwrap();
    assert_eq!(laid(&app, "t0000"), start);
}

fn is_inside(s: &Scene, n: &SceneNode, group: &str) -> bool {
    let mut up = n.parent.clone();
    while let Some(p) = up {
        if p == group {
            return true;
        }
        up = node(s, &p).parent;
    }
    false
}

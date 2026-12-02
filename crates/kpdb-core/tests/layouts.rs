//! Seam: `Session` (open, layout, apply, undo, save) against Projects in
//! temporary folders, with Layout files under `layouts/`.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use kpdb_core::command::Session;

static N: AtomicU32 = AtomicU32::new(0);

fn project(files: &[(&str, &str)]) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "kpdb-layout-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::SeqCst)
    ));
    for (name, content) in files {
        let p = dir.join(name);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, content).unwrap();
    }
    dir
}

#[allow(dead_code)]
fn read(dir: &Path, name: &str) -> String {
    fs::read_to_string(dir.join(name)).unwrap()
}

const TWO_TABLES: &str = r#"format_version = 1

[tables.customer]
primary_key = ["id"]

[tables.customer.fields.id]
type = "integer"

[tables.invoice]

[tables.invoice.fields.id]
type = "integer"

[tables.invoice.fields.customer_id]
type = "integer"
"#;

#[test]
fn objects_without_entries_are_auto_placed_without_dirtying_anything() {
    let dir = project(&[("kpdb.toml", TWO_TABLES)]);
    let s = Session::open(&dir).unwrap();
    let l = s.layout();
    let c = &l.nodes["customer"];
    let i = &l.nodes["invoice"];
    assert!(!c.stored && !i.stored);
    assert_eq!((c.x, c.y), (0, 0));
    assert!(
        i.x > c.x && i.y == c.y,
        "second table goes right of the first"
    );
    assert_eq!((c.x % 8, c.y % 8, i.x % 8, i.y % 8), (0, 0, 0, 0));
    assert!(!s.is_dirty());
    assert!(!dir.join("layouts").exists());
}

use kpdb_core::command::MoveNode;

#[test]
fn a_move_creates_the_layout_file_snapped_to_the_grid_and_undo_removes_it() {
    let dir = project(&[("kpdb.toml", TWO_TABLES)]);
    let mut s = Session::open(&dir).unwrap();
    let applied = s.apply(&MoveNode::new("main", "customer", 13, -3)).unwrap();
    assert_eq!(applied.changed_ids, vec!["customer".to_string()]);
    assert_eq!(applied.files, vec!["layouts/main.toml".to_string()]);
    assert!(s.is_dirty());
    assert!(
        !dir.join("layouts").exists(),
        "nothing is written before save"
    );
    s.set_active_layout(Some("main"));
    let c = &s.layout().nodes["customer"];
    assert!(c.stored);
    assert_eq!((c.x, c.y), (16, 0));
    assert_eq!(s.save().unwrap(), vec!["layouts/main.toml".to_string()]);
    // The moved Table's entry, and the one Table that auto-placement would
    // have slid into its old slot: it is pinned where it is, so it stays put.
    assert_eq!(
        read(&dir, "layouts/main.toml"),
        "format_version = 1\n\n[entries.customer]\nparent = \"\"\nx = 16\ny = 0\n\n[entries.invoice]\nparent = \"\"\nx = 224\ny = 0\n"
    );
    // the manifest was not touched
    assert_eq!(read(&dir, "kpdb.toml"), TWO_TABLES);
    assert!(s.undo().unwrap());
    assert!(!s.layout().nodes["customer"].stored);
    s.save().unwrap();
    assert!(!dir.join("layouts/main.toml").exists());
    assert!(s.redo().unwrap());
    assert_eq!(
        (
            s.layout().nodes["customer"].x,
            s.layout().nodes["customer"].y
        ),
        (16, 0)
    );
}

#[test]
fn a_drag_is_one_undo_step_and_other_entries_survive() {
    let dir = fixture();
    let mut s = Session::open(&dir).unwrap();
    let before = read(&dir, "layouts/main.toml");
    for x in [24, 48, 96, 104] {
        let cmd = MoveNode::new("main", "customer", x, 40);
        s.apply_coalescing(&cmd, &cmd.coalescing_key()).unwrap();
    }
    assert_eq!(
        MoveNode::new("main", "customer", 0, 0).coalescing_key(),
        "move/customer"
    );
    assert_eq!(s.layout().nodes["customer"].x, 104);
    s.save().unwrap();
    let after = read(&dir, "layouts/main.toml");
    assert!(after.contains("x = 104\ny = 40"));
    assert!(after.contains("collapsed = true"), "other entries are kept");
    assert!(s.undo().unwrap());
    s.save().unwrap();
    assert_eq!(read(&dir, "layouts/main.toml"), before);
    assert!(!s.undo().unwrap(), "one step only");
}

#[test]
fn moving_something_that_does_not_exist_or_into_a_bad_layout_name_is_rejected() {
    let dir = project(&[("kpdb.toml", TWO_TABLES)]);
    let mut s = Session::open(&dir).unwrap();
    let r = s.apply(&MoveNode::new("main", "nope", 0, 0)).unwrap_err();
    assert_eq!(r.diagnostics[0].code, "KP0601");
    let r = s
        .apply(&MoveNode::new("../x", "customer", 0, 0))
        .unwrap_err();
    assert_eq!(r.diagnostics[0].code, "KP0854");
    assert!(!s.is_dirty());
}

use kpdb_core::command::{SetCollapsed, SetHidden};

#[test]
fn hide_and_collapse_write_entries_only_when_commanded_and_clean_up_after() {
    let dir = project(&[("kpdb.toml", TWO_TABLES)]);
    let mut s = Session::open(&dir).unwrap();
    s.set_active_layout(Some("main"));
    assert!(!s.is_dirty());
    let applied = s
        .apply(&SetHidden::new("main", &["customer", "invoice"], true))
        .unwrap();
    assert_eq!(applied.changed_ids, vec!["customer", "invoice"]);
    s.apply(&SetCollapsed::new("main", &["invoice"], true))
        .unwrap();
    let l = s.layout();
    assert!(l.nodes["customer"].hidden && !l.nodes["customer"].visible);
    assert!(l.nodes["invoice"].collapsed);
    // hiding does not invent a position for an auto-placed Object
    assert!(!l.nodes["customer"].stored);
    s.save().unwrap();
    let text = read(&dir, "layouts/main.toml");
    assert!(text.contains("hidden = true") && text.contains("collapsed = true"));
    assert!(!text.contains("x ="));
    // undoing both steps, one at a time
    assert!(s.undo().unwrap());
    assert!(!s.layout().nodes["invoice"].collapsed);
    // showing again removes the key and the then-empty entry
    s.apply(&SetHidden::new("main", &["customer", "invoice"], false))
        .unwrap();
    s.save().unwrap();
    assert_eq!(read(&dir, "layouts/main.toml"), "format_version = 1\n");
}

#[test]
fn a_group_entry_always_stores_its_anchor() {
    let dir = project(&[
        (
            "kpdb.toml",
            "format_version = 1\n[groups.sales]\n[tables.customer]\ngroup = \"sales\"\n[tables.customer.fields.id]\ntype = \"integer\"\n",
        ),
    ]);
    let mut s = Session::open(&dir).unwrap();
    s.apply(&SetCollapsed::new("main", &["sales"], true))
        .unwrap();
    s.set_active_layout(Some("main"));
    let g = &s.layout().nodes["sales"];
    assert!(g.stored && g.collapsed);
    // The anchor that auto-placement chose (the box's top-left was (0, 0)
    // while expanded, and the anchor sits inside the padding) is now stored.
    assert_eq!((g.x, g.y), (24, 56));
    assert!(read_after_save(&mut s, &dir).contains("x = 24\ny = 56"));
}

fn read_after_save(s: &mut Session, dir: &Path) -> String {
    s.save().unwrap();
    read(dir, "layouts/main.toml")
}

use kpdb_core::command::MoveIntoGroup;

#[test]
fn moving_into_another_group_keeps_the_on_screen_position_in_every_layout() {
    let dir = fixture();
    let mut s = Session::open(&dir).unwrap();
    let before = s.layout().nodes["customer"].clone();
    assert_eq!((before.abs_x, before.abs_y), (216, 144));
    s.apply(&MoveIntoGroup::new("customer", Some("billing"), "main"))
        .unwrap();
    let after = s.layout().nodes["customer"].clone();
    assert_eq!(after.parent.as_deref(), Some("billing"));
    assert_eq!((after.abs_x, after.abs_y), (216, 144), "did not jump");
    assert_eq!((after.x, after.y), (216 - 800, 144 - 120));
    assert!(s.layout().diagnostics.is_empty());
    // membership is in the manifest, the coordinates in the Layout
    s.save().unwrap();
    assert!(read(&dir, "kpdb.toml").contains("[tables.customer]\ngroup = \"billing\""));
    assert!(read(&dir, "layouts/main.toml").contains("parent = \"billing\""));
    // one undo step restores both files
    assert!(s.undo().unwrap());
    s.save().unwrap();
    assert!(read(&dir, "kpdb.toml").contains("[tables.customer]\ngroup = \"sales\""));
    assert_eq!(
        (
            s.layout().nodes["customer"].x,
            s.layout().nodes["customer"].y
        ),
        (16, 24)
    );
}

#[test]
fn moving_to_the_root_and_an_unplaced_object_get_their_position_written() {
    let dir = fixture();
    let mut s = Session::open(&dir).unwrap();
    // `vat_rate` has no entry in `main`: its auto-placed spot is preserved
    let before = s.layout().nodes["vat_rate"].clone();
    s.apply(&MoveIntoGroup::new("vat_rate", None, "main"))
        .unwrap();
    let after = s.layout().nodes["vat_rate"].clone();
    assert!(after.stored && after.parent.is_none());
    assert_eq!((after.abs_x, after.abs_y), (before.abs_x, before.abs_y));
    assert!(!read_after_save(&mut s, &dir).contains("group = "));
}

#[test]
fn a_move_into_a_group_can_be_refused() {
    let dir = fixture();
    let mut s = Session::open(&dir).unwrap();
    let r = s
        .apply(&MoveIntoGroup::new("customer", Some("nowhere"), "main"))
        .unwrap_err();
    assert_eq!(r.diagnostics[0].code, "KP0601");
    let r = s
        .apply(&MoveIntoGroup::new("sales", Some("billing"), "main"))
        .unwrap_err();
    assert_eq!(r.diagnostics[0].code, "KP0855");
    assert!(!s.is_dirty());
}

use kpdb_core::command::{AddTable, DeleteTable, SetDefaultLayout};

#[test]
fn an_id_still_in_a_layout_stays_reserved_after_its_object_is_deleted() {
    let dir = fixture();
    let mut s = Session::open(&dir).unwrap();
    s.apply(&DeleteTable {
        id: "settings".into(),
    })
    .unwrap();
    let applied = s
        .apply(&AddTable {
            id: Some("settings".into()),
            ..AddTable::default()
        })
        .unwrap();
    assert_eq!(applied.warnings.len(), 1);
    assert_eq!(applied.warnings[0].code, "KP0600");
    assert!(applied.warnings[0].message.contains("Layout \"main\""));
    // an Id no Layout knows is fine
    let applied = s
        .apply(&AddTable {
            id: Some("brand_new".into()),
            ..AddTable::default()
        })
        .unwrap();
    assert!(applied.warnings.is_empty());
}

#[test]
fn the_default_layout_is_a_manifest_key() {
    let dir = fixture();
    let mut s = Session::open(&dir).unwrap();
    s.apply(&SetDefaultLayout::new(Some("billing"))).unwrap();
    s.save().unwrap();
    assert!(read(&dir, "kpdb.toml").contains("default_layout = \"billing\""));
    assert_eq!(
        Session::open(&dir).unwrap().active_layout(),
        Some("billing")
    );
    s.apply(&SetDefaultLayout::new(None)).unwrap();
    s.save().unwrap();
    assert!(!read(&dir, "kpdb.toml").contains("default_layout"));
    let r = s
        .apply(&SetDefaultLayout::new(Some("Bad Name")))
        .unwrap_err();
    assert_eq!(r.diagnostics[0].code, "KP0854");
}

#[test]
fn the_layouts_folder_is_not_a_group_in_a_split_project() {
    let dir = project(&[
        ("kpdb.toml", "format_version = 1\n"),
        (
            "sales/group.toml",
            "[tables.customer.fields.id]\ntype = \"integer\"\n",
        ),
        (
            "layouts/main.toml",
            "[entries.sales]\nx = 8\ny = 8\n[entries.customer]\nparent = \"sales\"\nx = 8\ny = 8\n",
        ),
    ]);
    let mut s = Session::open(&dir).unwrap();
    s.set_active_layout(Some("main"));
    assert!(s.diagnostics().is_empty(), "{:?}", s.diagnostics());
    assert!(!s.layout().nodes.contains_key("layouts"));
    assert_eq!(s.layout().nodes["customer"].abs_x, 16);
    s.apply(&MoveNode::new("main", "customer", 40, 40)).unwrap();
    assert_eq!(s.save().unwrap(), vec!["layouts/main.toml".to_string()]);
}

fn fixture() -> PathBuf {
    fn copy(from: &Path, to: &Path) {
        fs::create_dir_all(to).unwrap();
        for e in fs::read_dir(from).unwrap() {
            let e = e.unwrap();
            let t = to.join(e.file_name());
            if e.path().is_dir() {
                copy(&e.path(), &t);
            } else {
                fs::copy(e.path(), t).unwrap();
            }
        }
    }
    let dir = project(&[]);
    copy(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/layouts"),
        &dir,
    );
    dir
}

#[test]
fn the_default_layout_places_children_relative_to_their_group() {
    let dir = fixture();
    let s = Session::open(&dir).unwrap();
    assert_eq!(s.active_layout(), Some("main"));
    assert_eq!(s.layout_names(), vec!["billing", "main"]);
    let l = s.layout();
    assert!(l.diagnostics.is_empty(), "{:?}", l.diagnostics);
    let c = &l.nodes["customer"];
    assert!(c.stored);
    assert_eq!((c.x, c.y), (16, 24));
    assert_eq!((c.abs_x, c.abs_y), (216, 144));
    assert_eq!(c.parent.as_deref(), Some("sales"));
    // The Group box is the padded bounding box of its children, so its
    // top-left differs from its anchor.
    let g = &l.nodes["sales"];
    assert_eq!((g.abs_x, g.abs_y), (200, 120));
    assert!(g.rect.x < g.abs_x + c.x && g.rect.y < g.abs_y + c.y);
    assert!(g.rect.x + g.rect.w >= l.nodes["order"].rect.x + l.nodes["order"].rect.w);
}

#[test]
fn sizes_are_derived_from_content_and_collapse_state() {
    let dir = fixture();
    let s = Session::open(&dir).unwrap();
    let l = s.layout();
    let two_fields = l.nodes["customer"].rect.h;
    let collapsed = l.nodes["order"].rect.h;
    assert!(collapsed < two_fields, "a collapsed Table is header-only");
    let eu = &l.nodes["eu"];
    assert!(eu.collapsed && eu.color.as_deref() == Some("teal"));
    assert_eq!((eu.rect.x, eu.rect.y), (eu.abs_x, eu.abs_y), "a tile");
    // The collapsed Group's contents are not drawn, but still resolved.
    assert!(!l.nodes["vat_rate"].visible);
}

#[test]
fn hidden_groups_hide_their_contents_and_layouts_differ() {
    let dir = fixture();
    let mut s = Session::open(&dir).unwrap();
    let main = s.layout();
    assert!(main.nodes["billing"].hidden && !main.nodes["invoice"].visible);
    assert!(main.nodes["sales"].visible);
    s.set_active_layout(Some("billing"));
    let b = s.layout();
    assert!(!b.nodes["sales"].visible && !b.nodes["customer"].visible);
    assert!(b.nodes["invoice"].visible);
    assert_eq!(
        (b.nodes["invoice"].abs_x, b.nodes["invoice"].abs_y),
        (72, 72)
    );
}

#[test]
fn a_broken_layout_degrades_to_auto_placement_with_a_diagnostic() {
    let dir = fixture();
    fs::write(dir.join("layouts/main.toml"), "[entries.customer\nx = 1").unwrap();
    let s = Session::open(&dir).expect("a broken Layout never blocks opening");
    let l = s.layout();
    assert_eq!(l.diagnostics.len(), 1);
    assert_eq!(l.diagnostics[0].code, "KP0850");
    assert_eq!(l.diagnostics[0].file.as_deref(), Some("layouts/main.toml"));
    assert!(l.nodes.values().all(|n| !n.stored));
    assert!(!s.is_dirty());
    // wrong types are broken too
    fs::write(
        dir.join("layouts/main.toml"),
        "[entries.customer]\nx = 1.5\n",
    )
    .unwrap();
    let s = Session::open(&dir).unwrap();
    assert_eq!(s.layout().diagnostics[0].code, "KP0850");
}

#[test]
fn a_missing_default_layout_file_is_noted_and_auto_places() {
    let dir = fixture();
    fs::remove_file(dir.join("layouts/main.toml")).unwrap();
    let s = Session::open(&dir).unwrap();
    let l = s.layout();
    assert_eq!(l.diagnostics[0].code, "KP0852");
    assert!(l.nodes.values().all(|n| !n.stored));
}

#[test]
fn only_the_active_layout_is_parsed() {
    let dir = fixture();
    fs::write(dir.join("layouts/billing.toml"), "this is not toml [").unwrap();
    let mut s = Session::open(&dir).unwrap();
    assert!(s.layout().diagnostics.is_empty());
    s.set_active_layout(Some("billing"));
    assert_eq!(s.layout().diagnostics[0].code, "KP0850");
}

#[test]
fn changing_group_in_the_files_reinterprets_coordinates_with_a_notice() {
    let dir = fixture();
    let manifest = fs::read_to_string(dir.join("kpdb.toml")).unwrap();
    // customer leaves `sales` for the root by hand
    fs::write(
        dir.join("kpdb.toml"),
        manifest.replacen(
            "[tables.customer]\ngroup = \"sales\"",
            "[tables.customer]",
            1,
        ),
    )
    .unwrap();
    let s = Session::open(&dir).unwrap();
    let l = s.layout();
    let c = &l.nodes["customer"];
    assert_eq!((c.x, c.y, c.abs_x, c.abs_y), (16, 24, 16, 24));
    assert_eq!(l.diagnostics.len(), 1);
    assert_eq!(l.diagnostics[0].code, "KP0853");
    assert_eq!(l.diagnostics[0].id_path.as_deref(), Some("customer"));
}

#[test]
fn auto_placement_is_deterministic_and_leaves_stored_positions_alone() {
    let dir = fixture();
    fs::remove_file(dir.join("layouts/billing.toml")).unwrap();
    // only `customer` is placed; the rest is auto-placed below it
    fs::write(
        dir.join("layouts/main.toml"),
        "[entries.customer]\nparent = \"sales\"\nx = 16\ny = 24\n",
    )
    .unwrap();
    let a = Session::open(&dir).unwrap().layout();
    let b = Session::open(&dir).unwrap().layout();
    let pos = |r: &kpdb_core::layout::Resolved| -> Vec<(String, i64, i64)> {
        r.nodes
            .values()
            .map(|n| (n.id.clone(), n.abs_x, n.abs_y))
            .collect()
    };
    assert_eq!(pos(&a), pos(&b));
    assert_eq!((a.nodes["customer"].x, a.nodes["customer"].y), (16, 24));
    let order = &a.nodes["order"];
    assert!(!order.stored);
    assert!(order.rect.y >= a.nodes["customer"].rect.y + a.nodes["customer"].rect.h);
    // siblings never overlap
    let all: Vec<_> = a.nodes.values().collect();
    for (i, p) in all.iter().enumerate() {
        for q in &all[i + 1..] {
            if p.parent != q.parent {
                continue;
            }
            let (r, s) = (p.rect, q.rect);
            let disjoint =
                r.x + r.w <= s.x || s.x + s.w <= r.x || r.y + r.h <= s.y || s.y + s.h <= r.y;
            assert!(disjoint, "{} overlaps {}", p.id, q.id);
        }
    }
}

const THREE_TABLES_TWO_GROUPS: &str = r#"format_version = 1

[groups.sales]
[groups.billing]

[tables.customer]
group = "sales"
[tables.customer.fields.id]
type = "integer"

[tables.order]
group = "sales"
[tables.order.fields.id]
type = "integer"

[tables.invoice]
group = "billing"
[tables.invoice.fields.id]
type = "integer"
"#;

/// Where every Group and Object is on the canvas.
fn placements(s: &Session) -> std::collections::BTreeMap<String, (i64, i64)> {
    s.layout()
        .nodes
        .iter()
        .map(|(id, n)| (id.clone(), (n.abs_x, n.abs_y)))
        .collect()
}

#[test]
fn moving_one_auto_placed_table_moves_nothing_else_and_lands_where_it_was_put() {
    let dir = project(&[("kpdb.toml", THREE_TABLES_TWO_GROUPS)]);
    let mut s = Session::open(&dir).unwrap();
    s.set_active_layout(Some("main"));
    let before = placements(&s);
    s.apply(&MoveNode::new("main", "customer", 400, 80))
        .unwrap();
    let after = placements(&s);
    // the moved Table is exactly 400, 80 from its Group's anchor
    let sales = s.layout().nodes["sales"].clone();
    assert_eq!(
        after["customer"],
        (sales.abs_x + 400, sales.abs_y + 80),
        "lands where it was put"
    );
    // nothing else shifted: not its sibling that auto-placement would have slid
    // into the gap, not the Groups, not the other Group's Table
    for id in ["order", "sales", "billing", "invoice"] {
        assert_eq!(after[id], before[id], "{id} moved");
    }
}

#[test]
fn a_table_dropped_into_another_auto_placed_group_lands_where_it_was_dropped() {
    use kpdb_core::command::{Batch, MoveObject};
    let dir = project(&[("kpdb.toml", THREE_TABLES_TWO_GROUPS)]);
    let mut s = Session::open(&dir).unwrap();
    s.set_active_layout(Some("main"));
    let before = placements(&s);
    let sales = s.layout().nodes["sales"].clone();
    // drag Customer 600 units right and 40 down (relative to Sales), then drop it into Billing
    let (x, y) = (600, 40);
    s.apply(&Batch {
        commands: vec![
            Box::new(MoveNode::new("main", "customer", x, y)),
            Box::new(MoveObject {
                id: "customer".into(),
                to: Some("billing".into()),
            }),
        ],
    })
    .unwrap();
    let after = placements(&s);
    assert_eq!(
        s.project().manifest.tables["customer"].group.as_deref(),
        Some("billing")
    );
    assert_eq!(
        after["customer"],
        (sales.abs_x + x, sales.abs_y + y),
        "where it was dropped"
    );
    for id in ["order", "sales", "billing", "invoice"] {
        assert_eq!(after[id], before[id], "{id} moved");
    }
    // one step undoes all of it
    assert!(s.undo().unwrap());
    assert_eq!(placements(&s), before);
}

#[test]
fn a_layout_that_stores_every_position_gets_no_extra_entries_from_a_move() {
    let dir = project(&[("kpdb.toml", TWO_TABLES)]);
    let mut s = Session::open(&dir).unwrap();
    s.apply(&MoveNode::new("main", "customer", 0, 0)).unwrap(); // pins both
    let entries = |s: &Session| {
        s.file_text("layouts/main.toml")
            .unwrap()
            .matches("[entries.")
            .count()
    };
    assert_eq!(entries(&s), 2);
    s.apply(&MoveNode::new("main", "invoice", 400, 0)).unwrap();
    assert_eq!(entries(&s), 2, "nothing left to pin");
}

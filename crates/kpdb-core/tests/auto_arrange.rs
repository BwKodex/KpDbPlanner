//! Seam: `ArrangePlan` + `Session` (plan from a snapshot, apply one command,
//! undo, save) against Projects in temporary folders.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

use kpdb_core::auto_arrange::{codes, ArrangePlan, Options};
use kpdb_core::command::Session;
use kpdb_core::layout::Resolved;

static N: AtomicU32 = AtomicU32::new(0);

/// A Project of `groups` Groups with `per` Tables each; every Table but the
/// first of its Group has a foreign key to the first of the Group.
fn project(groups: usize, per: usize) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "kpdb-arr-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::SeqCst)
    ));
    fs::create_dir_all(&dir).unwrap();
    let mut s = String::from("format_version = 1\n");
    for g in 0..groups {
        s.push_str(&format!("\n[groups.g{g}]\n"));
    }
    for g in 0..groups {
        for t in 0..per {
            s.push_str(&format!(
                "\n[tables.t{g}_{t}]\ngroup = \"g{g}\"\n\n[tables.t{g}_{t}.fields.id]\ntype = \"integer\"\n"
            ));
            if t > 0 {
                s.push_str(&format!(
                    "\n[tables.t{g}_{t}.fields.ref_id]\ntype = \"integer\"\n\n[tables.t{g}_{t}.foreign_keys.fk]\nfields = [\"ref_id\"]\nreferences = \"t{g}_0\"\n"
                ));
            }
        }
    }
    fs::write(dir.join("kpdb.toml"), s).unwrap();
    dir
}

fn plan(s: &Session, group: Option<&str>, keep: bool) -> ArrangePlan {
    let r = s.resolve_layout(Some("auto"));
    ArrangePlan::new(s.project(), &r, "auto", group, keep).unwrap()
}

fn overlaps(r: &Resolved) -> usize {
    let nodes: Vec<_> = r.nodes.values().collect();
    let mut n = 0;
    for (i, a) in nodes.iter().enumerate() {
        for b in &nodes[i + 1..] {
            if a.parent == b.parent {
                let (p, q) = (a.rect, b.rect);
                if p.x < q.x + q.w && q.x < p.x + p.w && p.y < q.y + q.h && q.y < p.y + p.h {
                    n += 1;
                }
            }
        }
    }
    n
}

#[test]
fn arranging_the_project_writes_every_position_as_one_undo_step() {
    let dir = project(3, 6);
    let mut s = Session::open(&dir).unwrap();
    let cmd = plan(&s, None, false).run(&mut Options::default()).unwrap();
    assert_eq!(cmd.entries.len(), 3 + 18);
    s.apply(&cmd).unwrap();
    let r = s.resolve_layout(Some("auto"));
    assert!(r.nodes.values().all(|n| n.stored));
    assert_eq!(overlaps(&r), 0);
    let text = s.file_text("layouts/auto.toml").unwrap().to_string();
    assert!(
        text.starts_with("format_version = 1\n\n[entries.g0]"),
        "{text}"
    );
    // Groups contain their Tables
    for n in r.nodes.values().filter(|n| n.parent.is_some()) {
        let g = &r.nodes[n.parent.as_deref().unwrap()];
        assert!(n.rect.x >= g.rect.x && n.rect.x + n.rect.w <= g.rect.x + g.rect.w);
        assert!(n.rect.y >= g.rect.y && n.rect.y + n.rect.h <= g.rect.y + g.rect.h);
    }
    assert!(s.undo().unwrap());
    assert!(!s.can_undo(), "one command is one undo step");
    assert!(s.file_text("layouts/auto.toml").is_none());
}

#[test]
fn a_group_subtree_arranges_only_that_group() {
    let dir = project(2, 6);
    let mut s = Session::open(&dir).unwrap();
    let cmd = plan(&s, Some("g1"), false)
        .run(&mut Options::default())
        .unwrap();
    let ids: Vec<&str> = cmd.entries.iter().map(|e| e.id.as_str()).collect();
    assert!(ids.contains(&"g1") && ids.contains(&"t1_3"));
    assert!(!ids.contains(&"g0") && !ids.contains(&"t0_0"));
    s.apply(&cmd).unwrap();
    assert_eq!(overlaps(&s.resolve_layout(Some("auto"))), 0);
}

#[test]
fn keep_existing_places_only_objects_without_an_entry() {
    let dir = project(1, 5);
    // A Layout with entries for two nodes only. (A move would pin the others
    // as well, which is right for a move but not what this test is about.)
    std::fs::create_dir_all(dir.join("layouts")).unwrap();
    std::fs::write(
        dir.join("layouts/auto.toml"),
        "format_version = 1\n\n[entries.g0]\nparent = \"\"\nx = 16\ny = 16\n\n[entries.t0_2]\nparent = \"g0\"\nx = 800\ny = 400\n",
    )
    .unwrap();
    let mut s = Session::open(&dir).unwrap();
    let before = s.resolve_layout(Some("auto"));
    let cmd = plan(&s, None, true).run(&mut Options::default()).unwrap();
    let ids: Vec<&str> = cmd.entries.iter().map(|e| e.id.as_str()).collect();
    assert_eq!(ids.len(), 4, "{ids:?}");
    assert!(!ids.contains(&"t0_2") && !ids.contains(&"g0"));
    s.apply(&cmd).unwrap();
    let after = s.resolve_layout(Some("auto"));
    assert_eq!(
        (after.nodes["t0_2"].x, after.nodes["t0_2"].y),
        (before.nodes["t0_2"].x, before.nodes["t0_2"].y)
    );
    assert_eq!(overlaps(&after), 0);
}

#[test]
fn existing_entries_keep_their_other_keys_and_comments() {
    let dir = project(1, 3);
    fs::create_dir_all(dir.join("layouts")).unwrap();
    fs::write(
        dir.join("layouts/auto.toml"),
        "format_version = 1\n\n# keep me\n[entries.t0_1]\nx = 8\ny = 8\nhidden = true # why\n",
    )
    .unwrap();
    let mut s = Session::open(&dir).unwrap();
    let cmd = plan(&s, None, false).run(&mut Options::default()).unwrap();
    s.apply(&cmd).unwrap();
    let text = s.file_text("layouts/auto.toml").unwrap();
    assert!(
        text.contains("# keep me") && text.contains("hidden = true # why"),
        "{text}"
    );
    assert!(s.resolve_layout(Some("auto")).nodes["t0_1"].hidden);
}

/// End to end on 5,000 Tables (plan, arrange, write the Layout through the
/// command): `cargo test --release -p kpdb-core --test auto_arrange -- --ignored --nocapture`
#[test]
#[ignore = "release-mode performance check"]
fn five_thousand_tables_end_to_end_within_three_seconds() {
    let dir = project(50, 100);
    let mut s = Session::open(&dir).unwrap();
    let t = std::time::Instant::now();
    let resolved = s.resolve_layout(Some("auto"));
    let plan = ArrangePlan::new(s.project(), &resolved, "auto", None, false).unwrap();
    let cmd = plan.run(&mut Options::default()).unwrap();
    let arranged = t.elapsed();
    s.apply(&cmd).unwrap();
    let total = t.elapsed();
    println!("5000 tables: arrange {arranged:?}, with applying the command {total:?}");
    assert!(total < std::time::Duration::from_secs(3), "{total:?}");
    assert_eq!(overlaps(&s.resolve_layout(Some("auto"))), 0);
}

#[test]
fn cancelling_reports_kp1001_and_changes_nothing() {
    let dir = project(2, 4);
    let s = Session::open(&dir).unwrap();
    let always = || true;
    let e = plan(&s, None, false)
        .run(&mut Options {
            cancel: Some(&always),
            ..Options::default()
        })
        .unwrap_err();
    assert_eq!(e.code, codes::CANCELLED);
    assert!(!s.is_dirty());
}

#[test]
fn arranging_an_object_as_a_group_is_rejected() {
    let dir = project(1, 2);
    let s = Session::open(&dir).unwrap();
    let r = s.resolve_layout(Some("auto"));
    let e = ArrangePlan::new(s.project(), &r, "auto", Some("t0_0"), false)
        .err()
        .unwrap();
    assert_eq!(e.code, codes::NOT_A_GROUP);
}

//! Seam: the `Session` API for external changes (#32): which files hold
//! unsaved edits, taking the disk version of single files, keeping ours, and
//! snapshotting and restoring unsaved work.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

use kpdb_core::command::{AddTable, Session};

static N: AtomicU32 = AtomicU32::new(0);

fn project(files: &[(&str, &str)]) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "kpdb-ext-{}-{}",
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

const MANIFEST: &str = "format_version = 1\nname = \"shop\"\n";
const LAYOUT: &str = "format_version = 1\n";

fn add(id: &str) -> AddTable {
    AddTable {
        id: Some(id.into()),
        ..Default::default()
    }
}

fn two_files() -> PathBuf {
    project(&[("kpdb.toml", MANIFEST), ("layouts/main.toml", LAYOUT)])
}

#[test]
fn dirty_files_lists_exactly_the_files_with_unsaved_edits() {
    let dir = two_files();
    let mut s = Session::open(&dir).unwrap();
    assert!(s.dirty_files().is_empty());
    s.apply(&add("invoice")).unwrap();
    assert_eq!(s.dirty_files(), vec!["kpdb.toml".to_string()]);
    s.save().unwrap();
    assert!(s.dirty_files().is_empty());
}

#[test]
fn take_theirs_loads_one_file_and_keeps_edits_in_the_others() {
    let dir = two_files();
    let mut s = Session::open(&dir).unwrap();
    s.apply(&add("invoice")).unwrap();
    // another program rewrites the Layout file, which we did not touch
    let theirs = format!("{LAYOUT}# edited elsewhere\n");
    fs::write(dir.join("layouts/main.toml"), &theirs).unwrap();
    assert_eq!(s.changed_on_disk(), vec!["layouts/main.toml".to_string()]);

    s.take_theirs(&["layouts/main.toml".to_string()]).unwrap();

    assert_eq!(s.file_text("layouts/main.toml"), Some(theirs.as_str()));
    assert!(s.changed_on_disk().is_empty());
    assert_eq!(s.dirty_files(), vec!["kpdb.toml".to_string()]);
    assert!(s.project().manifest.tables.contains_key("invoice"));
}

#[test]
fn take_theirs_discards_our_edits_to_that_file_and_follows_a_deletion() {
    let dir = two_files();
    let mut s = Session::open(&dir).unwrap();
    s.apply(&add("invoice")).unwrap();
    let theirs = format!("{MANIFEST}\n[tables.payment]\ndisplay_name = \"Payment\"\n");
    fs::write(dir.join("kpdb.toml"), &theirs).unwrap();
    s.take_theirs(&["kpdb.toml".to_string()]).unwrap();
    assert!(!s.is_dirty());
    assert!(s.project().manifest.tables.contains_key("payment"));
    assert!(!s.project().manifest.tables.contains_key("invoice"));

    fs::remove_file(dir.join("layouts/main.toml")).unwrap();
    s.take_theirs(&["layouts/main.toml".to_string()]).unwrap();
    assert!(s.file_text("layouts/main.toml").is_none());
    assert!(s.changed_on_disk().is_empty());
}

#[test]
fn keep_mine_accepts_the_disk_version_as_seen_so_the_next_save_overwrites_it() {
    let dir = two_files();
    let mut s = Session::open(&dir).unwrap();
    s.apply(&add("invoice")).unwrap();
    fs::write(dir.join("kpdb.toml"), format!("{MANIFEST}# theirs\n")).unwrap();
    assert!(
        s.save().is_err(),
        "a changed file is never overwritten silently"
    );

    s.keep_mine(&["kpdb.toml".to_string()]);
    assert!(s.changed_on_disk().is_empty());
    assert_eq!(s.dirty_files(), vec!["kpdb.toml".to_string()]);
    s.save().unwrap();
    assert!(fs::read_to_string(dir.join("kpdb.toml"))
        .unwrap()
        .contains("invoice"));
}

#[test]
fn an_unparsable_disk_version_is_refused_and_nothing_changes() {
    let dir = two_files();
    let mut s = Session::open(&dir).unwrap();
    s.apply(&add("invoice")).unwrap();
    fs::write(dir.join("kpdb.toml"), "format_version = [oops\n").unwrap();
    let before = s.file_text("kpdb.toml").unwrap().to_string();
    let err = s.take_theirs(&["kpdb.toml".to_string()]).unwrap_err();
    assert!(!err.is_empty());
    assert_eq!(s.file_text("kpdb.toml").unwrap(), before);
    assert!(s.project().manifest.tables.contains_key("invoice"));
}

#[test]
fn unsaved_edits_survive_a_crash_as_a_snapshot_and_restore_into_a_new_session() {
    let dir = two_files();
    let snapshot = {
        let mut s = Session::open(&dir).unwrap();
        s.apply(&add("invoice")).unwrap();
        s.unsaved()
        // the session is dropped without saving: the "crash"
    };
    assert_eq!(snapshot.len(), 1);
    assert_eq!(snapshot[0].path, "kpdb.toml");
    let mut s = Session::open(&dir).unwrap();
    assert!(!s.is_dirty());
    let r = s.restore_unsaved(&snapshot).unwrap();
    assert_eq!(r.restored, vec!["kpdb.toml".to_string()]);
    assert!(r.skipped.is_empty());
    assert!(s.is_dirty());
    assert!(s.project().manifest.tables.contains_key("invoice"));
    s.save().unwrap();
    assert!(fs::read_to_string(dir.join("kpdb.toml"))
        .unwrap()
        .contains("invoice"));
}

#[test]
fn restoring_skips_a_file_that_changed_on_disk_after_the_snapshot() {
    let dir = two_files();
    let snapshot = {
        let mut s = Session::open(&dir).unwrap();
        s.apply(&add("invoice")).unwrap();
        s.unsaved()
    };
    fs::write(
        dir.join("kpdb.toml"),
        format!("{MANIFEST}# agent was here\n"),
    )
    .unwrap();
    let mut s = Session::open(&dir).unwrap();
    let r = s.restore_unsaved(&snapshot).unwrap();
    assert_eq!(r.skipped, vec!["kpdb.toml".to_string()]);
    assert!(r.restored.is_empty());
    assert!(!s.is_dirty());
    assert!(!s.project().manifest.tables.contains_key("invoice"));
}

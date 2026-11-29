//! The target-agnostic sync pieces: all-or-nothing commit, the next
//! Baseline, and the sync Baseline file.
use std::fs;
use std::path::PathBuf;

use kpdb_core::merge::{ObjectState, Val};
use kpdb_core::sync::commit::{commit, CommitError, Write};
use kpdb_core::sync::{settle, StateBaseline};

fn dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("kpdb-core-sync-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn a_failing_commit_restores_every_file() {
    let d = dir("rollback");
    fs::write(d.join("a.txt"), "old a").unwrap();
    fs::create_dir(d.join("blocked")).unwrap(); // a folder where a file should go
    let writes = vec![
        Write {
            path: d.join("a.txt"),
            content: Some("new a".into()),
            expected: Some("old a".into()),
        },
        Write {
            path: d.join("fresh/b.txt"),
            content: Some("new b".into()),
            expected: None,
        },
        Write {
            path: d.join("blocked"),
            content: Some("c".into()),
            expected: None,
        },
    ];
    // staging works; renaming over the folder fails after two files were
    // already replaced, and both are put back
    assert!(matches!(commit(&writes), Err(CommitError::Io { .. })));
    assert_eq!(fs::read_to_string(d.join("a.txt")).unwrap(), "old a");
    assert!(!d.join("fresh/b.txt").exists());
    assert!(d.join("blocked").is_dir());
}

#[test]
fn an_io_failure_midway_rolls_back_files_and_folders() {
    let d = dir("midway");
    fs::write(d.join("a.txt"), "old a").unwrap();
    fs::write(d.join("file"), "in the way").unwrap();
    let writes = vec![
        Write {
            path: d.join("a.txt"),
            content: Some("new a".into()),
            expected: Some("old a".into()),
        },
        Write {
            path: d.join("new/dir/b.txt"),
            content: Some("new b".into()),
            expected: None,
        },
        // its parent "folder" is a file: cannot be staged
        Write {
            path: d.join("file/c.txt"),
            content: Some("c".into()),
            expected: None,
        },
    ];
    assert!(matches!(commit(&writes), Err(CommitError::Io { .. })));
    assert_eq!(fs::read_to_string(d.join("a.txt")).unwrap(), "old a");
    assert!(!d.join("new").exists(), "created folders are removed again");
    assert_eq!(fs::read_to_string(d.join("file")).unwrap(), "in the way");
    let leftovers: Vec<_> = fs::read_dir(&d)
        .unwrap()
        .filter_map(Result::ok)
        .filter(|e| e.file_name().to_string_lossy().contains("kpdb-tmp"))
        .collect();
    assert!(leftovers.is_empty());
}

#[test]
fn a_file_changed_meanwhile_stops_the_commit() {
    let d = dir("changed");
    fs::write(d.join("a.txt"), "someone else's").unwrap();
    let w = Write {
        path: d.join("a.txt"),
        content: Some("mine".into()),
        expected: Some("what I read".into()),
    };
    assert!(matches!(commit(&[w]), Err(CommitError::ChangedOnDisk(_))));
    assert_eq!(
        fs::read_to_string(d.join("a.txt")).unwrap(),
        "someone else's"
    );
}

fn state(attrs: &[(&str, i64)]) -> ObjectState {
    let mut s = ObjectState::default();
    for (k, v) in attrs {
        s.set("field:x", k, Val::Int(*v));
    }
    s
}

#[test]
fn settle_records_agreement_and_keeps_old_values_where_sides_differ() {
    let old = state(&[("length", 1), ("scale", 5)]);
    let p = state(&[("length", 2), ("scale", 7)]);
    let c = state(&[("length", 2), ("scale", 9)]);
    let next = settle(Some(&old), Some(&p), Some(&c)).unwrap();
    let a = &next.elements["field:x"];
    assert_eq!(a["length"], Val::Int(2), "agreed");
    assert_eq!(a["scale"], Val::Int(5), "still undecided: old value kept");
    // gone from both sides and from the Baseline
    assert!(settle(None, None, None).is_none());
    // present on one side only: stays as it was (a deletion not carried over)
    assert_eq!(settle(Some(&old), Some(&p), None), Some(old));
}

#[test]
fn the_sync_baseline_round_trips_through_toml() {
    let mut b = StateBaseline::new("django");
    let mut st = ObjectState::default();
    st.set("", "db_name", Val::Str("customer".into()));
    st.set("field:x", "default.value", Val::Float(2.5));
    st.set("field:x", "nullable", Val::Bool(true));
    st.set("", "primary_key", Val::List(vec!["id".into()]));
    b.objects.insert("customer".into(), st);
    let text = b.to_toml();
    assert_eq!(StateBaseline::parse(&text).unwrap(), b, "{text}");
}

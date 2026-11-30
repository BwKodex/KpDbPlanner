//! The Project file watcher against a real directory.

use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use kpdb_app::watcher::{ProjectWatcher, WatchEvent};

fn tmp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("kpdb-watch-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn watch(dir: &std::path::Path) -> (ProjectWatcher, Receiver<WatchEvent>) {
    watch_debounced(dir, Duration::from_millis(100))
}

fn watch_debounced(
    dir: &std::path::Path,
    debounce: Duration,
) -> (ProjectWatcher, Receiver<WatchEvent>) {
    let (tx, rx) = channel();
    let tx = Mutex::new(tx);
    let w = ProjectWatcher::start(
        dir,
        debounce,
        Arc::new(move |e| {
            let _ = tx.lock().unwrap().send(e);
        }),
    )
    .expect("watches");
    (w, rx)
}

/// Every changed path reported within `wait`.
fn changed_within(rx: &Receiver<WatchEvent>, wait: Duration) -> Vec<String> {
    let end = Instant::now() + wait;
    let mut all = Vec::new();
    while Instant::now() < end {
        if let Ok(WatchEvent::Changed(paths)) = rx.recv_timeout(Duration::from_millis(50)) {
            all.extend(paths);
        }
    }
    all
}

#[test]
fn an_edit_by_another_program_is_reported_as_a_project_relative_path() {
    let dir = tmp("edit");
    std::fs::create_dir_all(dir.join("sales")).unwrap();
    let (_w, rx) = watch(&dir);
    std::thread::sleep(Duration::from_millis(300)); // let the watch settle
    std::fs::write(dir.join("sales/group.toml"), "x = 1\n").unwrap();
    let paths = changed_within(&rx, Duration::from_secs(3));
    assert!(
        paths.iter().any(|p| p == "sales/group.toml"),
        "got {paths:?}"
    );
}

#[test]
fn a_burst_of_writes_is_one_batch_and_git_internals_are_ignored() {
    let dir = tmp("burst");
    std::fs::create_dir_all(dir.join(".git")).unwrap();
    // A batch ends after a quiet period with no new event. The period here is
    // long compared with how far apart a loaded CI runner (Windows especially)
    // can deliver the notifications of five quick writes; with 100 ms the
    // burst sometimes split in two.
    let (_w, rx) = watch_debounced(&dir, Duration::from_millis(1500));
    std::thread::sleep(Duration::from_millis(300));
    std::fs::write(dir.join(".git/index"), "x").unwrap();
    for i in 0..5 {
        std::fs::write(dir.join(format!("f{i}.toml")), "x").unwrap();
    }
    let mut batches = 0;
    let mut all = Vec::new();
    // long enough for the batch to close (quiet period) and for a split one to show
    let end = Instant::now() + Duration::from_secs(6);
    while Instant::now() < end {
        if let Ok(WatchEvent::Changed(p)) = rx.recv_timeout(Duration::from_millis(50)) {
            batches += 1;
            all.extend(p);
        }
    }
    assert!(all.iter().all(|p| !p.starts_with(".git")), "got {all:?}");
    assert!(all.iter().any(|p| p == "f4.toml"), "got {all:?}");
    assert_eq!(batches, 1, "debounced into one batch: {all:?}");
}

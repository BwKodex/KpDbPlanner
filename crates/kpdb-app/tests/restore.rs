//! Restore points: a copy of the files a Plan may change, made before it
//! is applied.

use kpdb_app::restore::{self, GIT_ADVICE};

fn project() -> (tempfile::TempDir, std::path::PathBuf, std::path::PathBuf) {
    let root = tempfile::tempdir().unwrap();
    let project = root.path().join("proj");
    std::fs::create_dir_all(project.join("sync")).unwrap();
    std::fs::write(project.join("kpdb.toml"), "format_version = 1\n").unwrap();
    std::fs::write(project.join("sync/s.baseline.toml"), "old baseline\n").unwrap();
    let data = root.path().join("appdata");
    (root, project, data)
}

#[test]
fn a_restore_point_holds_the_exact_bytes_of_the_files_and_notes_the_absent_ones() {
    let (_r, project, data) = project();
    let files = vec![
        "kpdb.toml".to_string(),
        "sync/s.baseline.toml".to_string(),
        "sync/new.sync.toml".to_string(), // does not exist yet
    ];
    let rp = restore::create(&data, &project, &files, "import s").unwrap();
    assert_eq!(rp.files, vec!["kpdb.toml", "sync/s.baseline.toml"]);
    assert_eq!(rp.absent, vec!["sync/new.sync.toml"]);
    assert_eq!(
        std::fs::read_to_string(rp.dir.join("files/sync/s.baseline.toml")).unwrap(),
        "old baseline\n"
    );
    assert!(rp.dir.starts_with(&data), "kept in the app data dir");
    assert!(!rp.dir.starts_with(&project), "never inside the Project");
    // the advice names git and says what was snapshotted
    assert!(rp.message.contains("git"), "{}", rp.message);
    assert!(rp.message.contains(&rp.dir.display().to_string()));
    assert!(GIT_ADVICE.contains("git"));
}

#[test]
fn restore_points_are_listed_newest_first_and_only_the_latest_are_kept() {
    let (_r, project, data) = project();
    let mut last = None;
    for i in 0..restore::KEEP + 3 {
        last = Some(
            restore::create(&data, &project, &["kpdb.toml".into()], &format!("n{i}")).unwrap(),
        );
    }
    let all = restore::list(&data, &project);
    assert_eq!(all.len(), restore::KEEP);
    assert_eq!(all[0].dir, last.unwrap().dir, "newest first");
}

#[test]
fn code_outside_the_project_folder_is_kept_inside_the_restore_point() {
    let (r, project, data) = project();
    std::fs::create_dir_all(r.path().join("backend")).unwrap();
    std::fs::write(r.path().join("backend/models.py"), "class A: pass\n").unwrap();
    let rp = restore::create(&data, &project, &["../backend/models.py".into()], "sync").unwrap();
    assert_eq!(rp.files, vec!["../backend/models.py"]);
    let stored = rp.dir.join("files/__up__/backend/models.py");
    assert_eq!(std::fs::read_to_string(stored).unwrap(), "class A: pass\n");
    // an absolute path is refused
    assert!(restore::create(&data, &project, &["/etc/hosts".into()], "x").is_err());
}

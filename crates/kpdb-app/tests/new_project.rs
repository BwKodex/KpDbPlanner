//! "New Project": create the manifest and agent guide in a folder, then open
//! it like any other Project.

use kpdb_app::AppCore;

fn scratch(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("kpdb-newproject-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

#[test]
fn a_new_project_in_an_empty_or_missing_folder_opens_with_its_name() {
    let dir = scratch("ok").join("my shop");
    let app = AppCore::new();
    let summary = app.new_project(&dir, None).unwrap();
    assert_eq!(summary.name, "my shop", "named after the folder by default");
    assert!(dir.join("kpdb.toml").is_file());
    assert!(dir.join("KPDB_GUIDE.md").is_file());
    assert_eq!(
        app.summary().unwrap().name,
        "my shop",
        "the new Project is the open one"
    );
}

#[test]
fn an_explicit_name_wins_over_the_folder_name() {
    let dir = scratch("named");
    let summary = AppCore::new().new_project(&dir, Some("Webshop")).unwrap();
    assert_eq!(summary.name, "Webshop");
}

#[test]
fn a_folder_that_already_holds_a_project_is_refused_and_left_alone() {
    let dir = scratch("exists");
    let app = AppCore::new();
    app.new_project(&dir, None).unwrap();
    let before = std::fs::read_to_string(dir.join("kpdb.toml")).unwrap();
    let err = app.new_project(&dir, Some("Other")).unwrap_err();
    assert_eq!(err.diagnostics[0].code, "KP0500");
    assert_eq!(
        std::fs::read_to_string(dir.join("kpdb.toml")).unwrap(),
        before
    );
}

#[test]
fn a_failed_new_project_keeps_the_open_one() {
    let a = scratch("keep-a");
    let b = scratch("keep-b");
    let app = AppCore::new();
    app.new_project(&a, Some("first")).unwrap();
    app.new_project(&b, None).unwrap();
    // `b` now holds a Project, so a second attempt fails; the open Project stays `b`
    assert!(app.new_project(&b, None).is_err());
    assert_eq!(
        app.summary().unwrap().name,
        b.file_name().unwrap().to_string_lossy()
    );
}

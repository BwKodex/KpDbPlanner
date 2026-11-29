//! `init`: create a new Project (seam: kpdb_core::lifecycle::init + open).

use kpdb_core::lifecycle::{init, InitOptions};

fn tmp(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("kpdb-init-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    d
}

#[test]
fn init_writes_a_valid_project_with_manifest_and_guide() {
    let dir = tmp("valid");
    let report = init(
        &dir,
        &InitOptions {
            name: Some("demo".into()),
            dialects: vec!["postgresql".into()],
        },
    )
    .unwrap();
    assert_eq!(report.written, vec!["kpdb.toml", "KPDB_GUIDE.md"]);

    let manifest = std::fs::read_to_string(dir.join("kpdb.toml")).unwrap();
    assert!(manifest.contains("format_version = 1"), "{manifest}");
    assert!(manifest.contains("generator = \"kpdb "), "{manifest}");

    let opened = kpdb_core::open(&dir);
    assert!(opened.diagnostics.is_empty(), "{:?}", opened.diagnostics);
    assert!(opened.project.is_some());

    let guide = std::fs::read_to_string(dir.join("KPDB_GUIDE.md")).unwrap();
    assert!(guide.contains("format_version = 1"), "{guide}");
}

#[test]
fn init_refuses_to_overwrite_an_existing_project() {
    let dir = tmp("refuse");
    init(&dir, &InitOptions::default()).unwrap();
    let before = std::fs::read_to_string(dir.join("kpdb.toml")).unwrap();
    let err = init(
        &dir,
        &InitOptions {
            name: Some("other".into()),
            dialects: vec![],
        },
    )
    .unwrap_err();
    assert_eq!(err.code, "KP0500");
    assert_eq!(
        std::fs::read_to_string(dir.join("kpdb.toml")).unwrap(),
        before
    );
}

#[test]
fn init_rejects_an_unknown_dialect() {
    let err = init(
        &tmp("dialect"),
        &InitOptions {
            name: None,
            dialects: vec!["oracle".into()],
        },
    )
    .unwrap_err();
    assert_eq!(err.code, "KP0500");
    assert!(err.message.contains("oracle"));
}

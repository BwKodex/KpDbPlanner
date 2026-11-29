//! Recovery snapshots (#32): unsaved edits are snapshotted into the app's
//! data directory (never the Project) and offered after a crash. A crash is
//! simulated by dropping an `AppCore` without saving or shutting down.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use kpdb_app::settings::Settings;
use kpdb_app::{AppCore, Attr, EditRequest};

static N: AtomicU32 = AtomicU32::new(0);

const MANIFEST: &str = r#"format_version = 1
name = "shop"

[tables.customer]
display_name = "Customer"
primary_key = ["id"]

[tables.customer.fields.id]
type = "integer"
"#;

fn scratch(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!(
        "kpdb-rec-{name}-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn project(name: &str) -> PathBuf {
    let dir = scratch(name);
    std::fs::write(dir.join("kpdb.toml"), MANIFEST).unwrap();
    dir
}

/// An app whose settings and recovery data live under `data`.
fn app_with(data: &Path) -> AppCore {
    AppCore::with_dirs(
        Settings::open(&data.join("settings.json")),
        data.join("recovery"),
    )
}

fn rename(app: &AppCore, to: &str) {
    app.edit(EditRequest::EditObject {
        id: "customer".into(),
        attrs: vec![Attr {
            key: "display_name".into(),
            value: Some(to.into()),
        }],
    })
    .unwrap();
}

fn name_of(app: &AppCore) -> String {
    app.object_details("customer").unwrap().header.display_name
}

#[test]
fn after_a_crash_the_unsaved_edits_are_offered_and_can_be_restored() {
    let dir = project("crash");
    let data = scratch("crash-data");
    {
        let app = app_with(&data);
        app.open_project(&dir).unwrap();
        rename(&app, "Client");
        assert!(app.write_recovery_snapshot().unwrap());
        // dropped without saving or shutting down: the crash
    }

    let app = app_with(&data);
    app.open_project(&dir).unwrap();
    assert_eq!(name_of(&app), "Customer", "the crash lost the edit");
    let offer = app.pending_recovery().unwrap().expect("an offer");
    assert_eq!(offer.files, vec!["kpdb.toml".to_string()]);

    let done = app.restore_recovery().unwrap();
    assert_eq!(done.restored, vec!["kpdb.toml".to_string()]);
    assert!(done.skipped.is_empty());
    assert!(done.event.reset && done.event.status.dirty);
    assert_eq!(name_of(&app), "Client");
}

#[test]
fn discarding_forgets_the_snapshot_and_changes_nothing() {
    let dir = project("discard");
    let data = scratch("discard-data");
    {
        let app = app_with(&data);
        app.open_project(&dir).unwrap();
        rename(&app, "Client");
        app.write_recovery_snapshot().unwrap();
    }
    let app = app_with(&data);
    app.open_project(&dir).unwrap();
    assert!(app.pending_recovery().unwrap().is_some());

    app.discard_recovery().unwrap();

    assert!(app.pending_recovery().unwrap().is_none());
    assert!(!app.summary().unwrap().status.dirty);
    assert_eq!(name_of(&app), "Customer");
}

#[test]
fn snapshots_live_in_the_data_directory_never_in_the_project() {
    let dir = project("where");
    let data = scratch("where-data");
    let app = app_with(&data);
    app.open_project(&dir).unwrap();
    rename(&app, "Client");
    app.write_recovery_snapshot().unwrap();

    let in_project: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(in_project, vec!["kpdb.toml".to_string()]);
    assert_eq!(
        std::fs::read_to_string(dir.join("kpdb.toml")).unwrap(),
        MANIFEST
    );
    assert!(std::fs::read_dir(data.join("recovery")).unwrap().count() >= 1);
}

#[test]
fn a_clean_project_has_no_snapshot_and_saving_makes_it_stale() {
    let dir = project("clean");
    let data = scratch("clean-data");
    let app = app_with(&data);
    app.open_project(&dir).unwrap();
    assert!(!app.write_recovery_snapshot().unwrap(), "nothing unsaved");

    rename(&app, "Client");
    assert!(app.write_recovery_snapshot().unwrap());
    app.save().unwrap();
    assert!(
        !app.write_recovery_snapshot().unwrap(),
        "saved: snapshot removed"
    );
    assert!(app.pending_recovery().unwrap().is_none());
}

#[test]
fn a_file_changed_on_disk_after_the_crash_is_not_overwritten_by_restoring() {
    let dir = project("stale");
    let data = scratch("stale-data");
    {
        let app = app_with(&data);
        app.open_project(&dir).unwrap();
        rename(&app, "Client");
        app.write_recovery_snapshot().unwrap();
    }
    std::fs::write(dir.join("kpdb.toml"), format!("{MANIFEST}# agent\n")).unwrap();

    let app = app_with(&data);
    app.open_project(&dir).unwrap();
    let done = app.restore_recovery().unwrap();

    assert!(done.restored.is_empty());
    assert_eq!(done.skipped, vec!["kpdb.toml".to_string()]);
    assert!(!app.summary().unwrap().status.dirty);
}

#[test]
fn snapshots_are_per_project_and_a_damaged_one_is_ignored() {
    let (a, b) = (project("pa"), project("pb"));
    let data = scratch("per-data");
    let app = app_with(&data);
    app.open_project(&a).unwrap();
    rename(&app, "Client");
    app.write_recovery_snapshot().unwrap();

    app.open_project(&b).unwrap();
    assert!(app.pending_recovery().unwrap().is_none(), "another Project");

    for e in std::fs::read_dir(data.join("recovery")).unwrap() {
        std::fs::write(e.unwrap().path(), "{ not json").unwrap();
    }
    app.open_project(&a).unwrap();
    assert!(app.pending_recovery().unwrap().is_none());
}

#[test]
fn recovery_needs_an_open_project() {
    let app = app_with(&scratch("none"));
    assert_eq!(
        app.pending_recovery().unwrap_err().diagnostics[0].code,
        "KP1500"
    );
}

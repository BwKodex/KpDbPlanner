//! Live-database import in the app (#48): progress, cancel, and secrets
//! that never reach the Project. SQLite files stand in for a server; the
//! PostgreSQL, MySQL and MSSQL readers are covered by kpdb-introspect.

mod common;

use std::sync::atomic::{AtomicU32, Ordering};

use kpdb_app::connections::{ConnectionInput, SecretStore};
use kpdb_app::PlanSelection;

const MANIFEST: &str = "format_version = 1\nname = \"App\"\n\n[sources.app]\nkind = \"database\"\ndialect = \"sqlite\"\nconnection = \"local\"\n";

const SQL: &str = "CREATE TABLE account (id INTEGER PRIMARY KEY, email TEXT NOT NULL);
CREATE TABLE audit_log (id INTEGER PRIMARY KEY, what TEXT);
CREATE TABLE invoice (id INTEGER PRIMARY KEY, total INTEGER);
CREATE TABLE payment (id INTEGER PRIMARY KEY, total INTEGER);";

fn live() -> (common::Env, std::path::PathBuf) {
    let e = common::env(MANIFEST, &[]);
    let db = e.root.path().join("app.db");
    rusqlite::Connection::open(&db)
        .unwrap()
        .execute_batch(SQL)
        .unwrap();
    e.app
        .connections()
        .save(ConnectionInput {
            name: "local".into(),
            dialect: "sqlite".into(),
            host: None,
            port: None,
            database: db.display().to_string(),
            user: None,
            password: None,
        })
        .unwrap();
    (e, db)
}

#[test]
fn a_saved_connection_imports_a_live_database_with_progress() {
    let (e, _db) = live();
    let events = std::sync::Mutex::new(Vec::new());
    let mut req = common::import_req("app");
    req.batch_size = Some(1);
    let job = e.app.plan_prepare(req).unwrap();
    let status = e.app.plan_run(job, &|ev| events.lock().unwrap().push(ev));
    assert_eq!(status.state, "done", "{status:?}");
    let events = events.into_inner().unwrap();
    assert!(
        events.iter().any(|ev| ev.total == 4 && ev.done > 0),
        "progress reported reads: {events:?}"
    );
    let view = e.app.plan_view().unwrap();
    assert_eq!(
        view.rows
            .iter()
            .filter(|r| r.change == "add_object")
            .count(),
        4
    );
    e.app.plan_apply(PlanSelection::default()).unwrap();
    let toml = common::read(&e, "kpdb.toml");
    assert!(toml.contains("[tables.account]") && toml.contains("[tables.payment]"));
}

#[test]
fn cancelling_a_running_import_changes_nothing() {
    let (e, _db) = live();
    let before = common::all_files(&e.project);
    let mut req = common::import_req("app");
    req.batch_size = Some(1);
    let job = e.app.plan_prepare(req).unwrap();
    let reads = AtomicU32::new(0);
    // the "Cancel" button, pressed after the first object was read
    let status = e.app.plan_run(job, &|ev| {
        if ev.done >= 1 && reads.fetch_add(1, Ordering::SeqCst) == 0 {
            e.app.job_cancel(ev.job).unwrap();
        }
    });
    assert_eq!(status.state, "cancelled", "{status:?}");
    assert!(status.plan_id.is_none());
    assert_eq!(e.app.job_status(job).unwrap().state, "cancelled");
    assert!(e.app.plan_view().is_err(), "no Plan was kept");
    assert_eq!(common::all_files(&e.project), before, "disk untouched");
    let s = e.app.summary().unwrap();
    assert!(!s.status.dirty && s.objects.is_empty(), "session untouched");
    assert!(e.app.restore_points().unwrap().is_empty());
}

#[test]
fn a_connection_that_cannot_be_reached_fails_the_job_without_leaking_the_password() {
    let manifest = "format_version = 1\n\n[sources.pg]\nkind = \"database\"\ndialect = \"postgresql\"\nconnection = \"prod\"\n";
    let e = common::env(manifest, &[]);
    e.app
        .connections()
        .save(ConnectionInput {
            name: "prod".into(),
            dialect: "postgresql".into(),
            host: Some("127.0.0.1".into()),
            port: Some(1), // nothing listens here
            database: "shop".into(),
            user: Some("app".into()),
            password: Some("hunter2-top-secret".into()),
        })
        .unwrap();
    let job = e.app.plan_prepare(common::import_req("pg")).unwrap();
    let status = e.app.plan_run(job, &|_| {});
    assert_eq!(status.state, "failed", "{status:?}");
    let shown = format!("{status:?}");
    assert!(!shown.contains("hunter2"), "diagnostics leaked: {shown}");
}

#[test]
fn no_secret_reaches_the_project_folder() {
    let (e, _db) = live();
    // a connection with a password, used by a Source; then import and save
    e.app
        .connections()
        .save(ConnectionInput {
            name: "prod".into(),
            dialect: "postgresql".into(),
            host: Some("db.internal".into()),
            port: None,
            database: "shop".into(),
            user: Some("app".into()),
            password: Some("hunter2-top-secret".into()),
        })
        .unwrap();
    e.app
        .set_source(kpdb_app::SourceInput {
            name: "pg".into(),
            kind: "database".into(),
            dialect: "postgresql".into(),
            path: None,
            connection: Some("prod".into()),
            include: vec![],
            exclude: vec![],
        })
        .unwrap();
    e.app.save().unwrap();
    common::plan(&e, common::import_req("app"));
    e.app.plan_apply(PlanSelection::default()).unwrap();
    assert_eq!(
        e.secrets.get("prod").unwrap().as_deref(),
        Some("hunter2-top-secret"),
        "the secret is in the keychain"
    );

    // nothing under the Project holds the password, the host's URL or the
    // location string; only the connection's name
    for (path, text) in common::all_files(&e.project) {
        assert!(!text.contains("hunter2"), "{path} holds the password");
        assert!(!text.contains("postgres://"), "{path} holds a URL");
        assert!(!text.contains("db.internal"), "{path} holds the host");
    }
    // and the restore points (which copy Project files) are clean too
    for (path, text) in common::all_files(&e.root.path().join("appdata")) {
        assert!(!text.contains("hunter2"), "{path} holds the password");
    }
    // the settings file has the host but never the password
    let settings = std::fs::read_to_string(e.root.path().join("settings.json")).unwrap();
    assert!(settings.contains("db.internal") && !settings.contains("hunter2"));
}

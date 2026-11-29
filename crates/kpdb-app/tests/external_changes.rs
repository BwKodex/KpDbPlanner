//! External changes at the command layer (#32): real files on disk, real
//! `AppCore`, and (where it matters) the real file watcher.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use kpdb_app::settings::Settings;
use kpdb_app::{AppCore, Attr, EditRequest, FileResolution, ResolveChoice};

static N: AtomicU32 = AtomicU32::new(0);

const MANIFEST: &str = r#"format_version = 1
name = "shop"

[tables.customer]
display_name = "Customer"
primary_key = ["id"]

[tables.customer.fields.id]
type = "integer"

[tables.invoice]
display_name = "Invoice"

[tables.invoice.fields.id]
type = "integer"
"#;

const LAYOUT: &str = "format_version = 1\n";

fn scratch(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!(
        "kpdb-ext-app-{name}-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn project(name: &str, manifest: &str) -> PathBuf {
    let dir = scratch(name);
    std::fs::write(dir.join("kpdb.toml"), manifest).unwrap();
    std::fs::create_dir_all(dir.join("layouts")).unwrap();
    std::fs::write(dir.join("layouts/main.toml"), LAYOUT).unwrap();
    dir
}

/// An AppCore with its settings and recovery data in a scratch directory.
fn app_in(data: &Path) -> AppCore {
    AppCore::with_settings(Settings::open(&data.join("settings.json")))
}

fn opened(name: &str) -> (AppCore, PathBuf) {
    let dir = project(name, MANIFEST);
    let app = app_in(&scratch(&format!("{name}-data")));
    app.open_project(&dir).unwrap();
    (app, dir)
}

fn rename_customer(dir: &Path, to: &str) {
    let text = std::fs::read_to_string(dir.join("kpdb.toml")).unwrap();
    std::fs::write(
        dir.join("kpdb.toml"),
        text.replace("\"Customer\"", &format!("\"{to}\"")),
    )
    .unwrap();
}

#[test]
fn an_external_edit_with_no_unsaved_work_reloads_and_names_the_changed_objects() {
    let (app, dir) = opened("reload");
    rename_customer(&dir, "Client");

    let change = app.handle_disk_change().unwrap();

    assert!(change.reloaded);
    assert_eq!(change.files, vec!["kpdb.toml".to_string()]);
    assert_eq!(change.changed_ids, vec!["customer".to_string()]);
    assert!(change.removed_ids.is_empty());
    assert!(change.conflicts.is_empty());
    assert!(change.event.as_ref().unwrap().reset);
    assert_eq!(
        app.object_details("customer").unwrap().header.display_name,
        "Client"
    );
}

#[test]
fn added_and_removed_objects_are_reported_too() {
    let (app, dir) = opened("addrem");
    let text = std::fs::read_to_string(dir.join("kpdb.toml")).unwrap();
    let cut = text.find("[tables.invoice]").unwrap();
    let next = format!(
        "{}\n[tables.payment]\ndisplay_name = \"Payment\"\n\n[tables.payment.fields.id]\ntype = \"integer\"\n",
        &text[..cut]
    );
    std::fs::write(dir.join("kpdb.toml"), next).unwrap();

    let change = app.handle_disk_change().unwrap();

    assert_eq!(change.changed_ids, vec!["payment".to_string()]);
    assert_eq!(change.removed_ids, vec!["invoice".to_string()]);
}

#[test]
fn the_apps_own_save_never_triggers_a_reload() {
    let (app, dir) = opened("own");
    app.move_node("customer", 40, 60, false).unwrap();
    app.save().unwrap();
    assert!(dir.join("layouts/default.toml").exists() || dir.join("layouts/main.toml").exists());

    let change = app.handle_disk_change().unwrap();

    assert!(change.files.is_empty());
    assert!(!change.reloaded);
    assert!(change.event.is_none());
    assert!(change.changed_ids.is_empty());
    assert!(!app.summary().unwrap().status.dirty);
}

#[test]
fn a_file_with_unsaved_edits_that_changed_on_disk_is_a_conflict_and_nothing_overwrites_it() {
    let (app, dir) = opened("dirty");
    edit_invoice_name(&app, "Bill");
    rename_customer(&dir, "Client");

    let change = app.handle_disk_change().unwrap();

    assert!(!change.reloaded);
    assert_eq!(change.files, vec!["kpdb.toml".to_string()]);
    assert_eq!(change.conflicts, vec!["kpdb.toml".to_string()]);
    assert!(change.changed_ids.is_empty(), "nothing was loaded");
    // our edit is still there, and saving is refused without confirmation
    assert_eq!(
        app.object_details("invoice").unwrap().header.display_name,
        "Bill"
    );
    assert_eq!(app.save().unwrap_err().diagnostics[0].code, "KP1502");
    let on_disk = std::fs::read_to_string(dir.join("kpdb.toml")).unwrap();
    assert!(on_disk.contains("Client") && !on_disk.contains("Bill"));
}

#[test]
fn with_unsaved_work_the_user_is_asked_about_every_changed_file_and_can_decide_per_file() {
    let (app, dir) = opened("mixed");
    app.move_node("customer", 40, 60, false).unwrap(); // dirties the Layout only
    rename_customer(&dir, "Client");

    let change = app.handle_disk_change().unwrap();

    assert!(!change.reloaded, "unsaved work: nothing is loaded unasked");
    assert_eq!(change.conflicts, vec!["kpdb.toml".to_string()]);
    assert!(change.unsaved.is_empty(), "kpdb.toml has no edits of ours");

    // taking theirs for the file we did not touch keeps the unsaved move
    let done = app
        .resolve_conflicts(&[FileResolution {
            file: "kpdb.toml".into(),
            choice: ResolveChoice::Theirs,
        }])
        .unwrap();
    assert_eq!(done.changed_ids, vec!["customer".to_string()]);
    assert!(
        app.summary().unwrap().status.dirty,
        "the move is still unsaved"
    );
}

#[test]
fn taking_theirs_loads_the_disk_version_and_reports_what_changed() {
    let (app, dir) = opened("theirs");
    edit_invoice_name(&app, "Bill");
    rename_customer(&dir, "Client");
    app.handle_disk_change().unwrap();

    let done = app
        .resolve_conflicts(&[FileResolution {
            file: "kpdb.toml".into(),
            choice: ResolveChoice::Theirs,
        }])
        .unwrap();

    assert!(done.reloaded);
    assert!(done.conflicts.is_empty());
    assert!(done.changed_ids.contains(&"customer".to_string()));
    assert!(
        done.changed_ids.contains(&"invoice".to_string()),
        "our edit was dropped"
    );
    assert_eq!(
        app.object_details("invoice").unwrap().header.display_name,
        "Invoice"
    );
    assert!(!app.summary().unwrap().status.dirty);
}

#[test]
fn keeping_mine_lets_the_next_save_overwrite_and_only_then() {
    let (app, dir) = opened("mine");
    edit_invoice_name(&app, "Bill");
    rename_customer(&dir, "Client");
    app.handle_disk_change().unwrap();
    assert_eq!(app.save().unwrap_err().diagnostics[0].code, "KP1502");

    let done = app
        .resolve_conflicts(&[FileResolution {
            file: "kpdb.toml".into(),
            choice: ResolveChoice::Mine,
        }])
        .unwrap();

    assert!(done.conflicts.is_empty());
    assert!(!done.reloaded);
    app.save().unwrap();
    let on_disk = std::fs::read_to_string(dir.join("kpdb.toml")).unwrap();
    assert!(on_disk.contains("Bill"));
}

#[test]
fn resolving_a_file_that_is_not_in_conflict_is_refused() {
    let (app, _dir) = opened("noconflict");
    let err = app
        .resolve_conflicts(&[FileResolution {
            file: "kpdb.toml".into(),
            choice: ResolveChoice::Mine,
        }])
        .unwrap_err();
    assert_eq!(err.diagnostics[0].code, "KP1571");
}

#[test]
fn a_changed_file_that_does_not_parse_keeps_the_last_good_version_and_says_why() {
    let (app, dir) = opened("broken");
    std::fs::write(dir.join("kpdb.toml"), "format_version = [oops\n").unwrap();

    let change = app.handle_disk_change().unwrap();

    assert!(!change.reloaded);
    assert_eq!(change.load_errors[0].code, "KP1570");
    assert!(change.load_errors.len() > 1, "the parse error follows");
    assert_eq!(
        app.object_details("customer").unwrap().header.display_name,
        "Customer",
        "still showing the last good version"
    );

    // the agent fixes the file: the next check loads it
    rename_customer_in(&dir, MANIFEST, "Client");
    let fixed = app.handle_disk_change().unwrap();
    assert!(fixed.reloaded && fixed.load_errors.is_empty());
    assert_eq!(fixed.changed_ids, vec!["customer".to_string()]);
}

#[test]
fn a_project_with_errors_opens_and_lists_them_with_file_and_line() {
    let manifest = format!(
        "{MANIFEST}\n[tables.invoice.foreign_keys.fk_customer]\nfields = [\"id\"]\nreferences = \"nowhere\"\nmystery_key = 1\n"
    );
    let dir = project("errors", &manifest);
    let app = app_in(&scratch("errors-data"));

    let summary = app
        .open_project(&dir)
        .expect("a broken Project still opens");

    assert!(summary.objects.iter().any(|o| o.id == "customer"));
    let diags = app.diagnostics().unwrap();
    assert!(!diags.is_empty());
    assert!(summary.status.errors + summary.status.warnings > 0);
    let located = diags
        .iter()
        .find(|d| d.file.is_some())
        .expect("a located problem");
    assert_eq!(located.file.as_deref(), Some("kpdb.toml"));
    assert!(located.line.is_some());
}

#[test]
fn a_broken_layout_file_degrades_to_automatic_placement_and_is_listed() {
    let dir = project("badlayout", MANIFEST);
    std::fs::write(dir.join("layouts/main.toml"), "format_version = [oops\n").unwrap();
    let app = app_in(&scratch("badlayout-data"));

    let summary = app.open_project(&dir).expect("opens");

    assert_eq!(summary.objects.len(), 2);
    assert!(app.scene(kpdb_app::ThemeName::Light).unwrap().nodes.len() >= 2);
    let diags = app.diagnostics().unwrap();
    assert!(
        diags
            .iter()
            .any(|d| d.file.as_deref() == Some("layouts/main.toml")),
        "{diags:?}"
    );
}

#[test]
fn a_manifest_that_cannot_be_read_is_refused_with_its_syntax_error_located() {
    let dir = project("nomanifest", "format_version = [oops\n");
    let app = app_in(&scratch("nomanifest-data"));
    let err = app.open_project(&dir).unwrap_err();
    assert!(!err.diagnostics.is_empty());
    assert_eq!(err.diagnostics[0].file.as_deref(), Some("kpdb.toml"));
    assert!(err.diagnostics[0].line.is_some());
}

#[test]
fn the_apps_own_writes_never_come_back_through_the_real_watcher_as_changes() {
    use std::sync::{mpsc::channel, Arc, Mutex};
    use std::time::{Duration, Instant};

    let (app, dir) = opened("watcher");
    let app = Arc::new(app);
    let (tx, rx) = channel();
    let tx = Mutex::new(tx);
    let handler = app.clone();
    app.watch_project(Arc::new(move |ev| {
        // what the shell does with every watcher batch
        let outcome = handler.handle_watch_event(ev);
        let _ = tx.lock().unwrap().send(outcome.change.map(|c| c.files));
    }))
    .unwrap();
    std::thread::sleep(Duration::from_millis(300));

    // our own save: the watcher fires, the handler finds nothing to do
    app.move_node("customer", 40, 60, false).unwrap();
    app.save().unwrap();
    let batch = rx
        .recv_timeout(Duration::from_secs(5))
        .expect("the watcher fired for our own write");
    assert_eq!(
        batch, None,
        "own write must not look like an external change"
    );
    assert!(!app.summary().unwrap().status.dirty);

    // an outside edit on the very same files is still noticed
    std::thread::sleep(Duration::from_millis(300));
    rename_customer(&dir, "Client");
    let end = Instant::now() + Duration::from_secs(5);
    let mut seen = None;
    while Instant::now() < end && seen.is_none() {
        if let Ok(Some(files)) = rx.recv_timeout(Duration::from_millis(100)) {
            seen = Some(files);
        }
    }
    assert_eq!(seen, Some(vec!["kpdb.toml".to_string()]));
}

#[test]
fn an_unreliable_watcher_marks_the_app_degraded_and_still_checks_the_disk() {
    let (app, dir) = opened("unreliable");
    rename_customer(&dir, "Client");
    let out = app.handle_watch_event(kpdb_app::watcher::WatchEvent::Unreliable(
        "queue overflow".into(),
    ));
    assert_eq!(out.degraded.unwrap().reason, "queue overflow");
    assert_eq!(
        out.change.unwrap().changed_ids,
        vec!["customer".to_string()]
    );

    // and an ordinary event is not degraded
    let out = app.handle_watch_event(kpdb_app::watcher::WatchEvent::Changed(vec![]));
    assert!(out.degraded.is_none() && out.change.is_none());
}

fn rename_customer_in(dir: &Path, base: &str, to: &str) {
    std::fs::write(
        dir.join("kpdb.toml"),
        base.replace("\"Customer\"", &format!("\"{to}\"")),
    )
    .unwrap();
}

fn edit_invoice_name(app: &AppCore, name: &str) {
    app.edit(EditRequest::EditObject {
        id: "invoice".into(),
        attrs: vec![Attr {
            key: "display_name".into(),
            value: Some(name.into()),
        }],
    })
    .unwrap();
}

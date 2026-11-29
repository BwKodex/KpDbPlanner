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
    assert!(app.summary().unwrap().status.dirty, "the move is still unsaved");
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
    assert!(done.changed_ids.contains(&"invoice".to_string()), "our edit was dropped");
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

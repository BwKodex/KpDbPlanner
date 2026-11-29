//! Seam: the command layer's `Session` API (open, apply, undo, save) against
//! Projects in temporary folders. Files are compared as bytes.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use kpdb_core::command::{AddTable, DeleteTable, SaveError, Session};

static N: AtomicU32 = AtomicU32::new(0);

/// A fresh temporary Project folder holding `files` (path, content).
fn project(files: &[(&str, &str)]) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "kpdb-cmd-{}-{}",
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

fn read(dir: &Path, name: &str) -> String {
    fs::read_to_string(dir.join(name)).unwrap()
}

const SINGLE: &str = r#"format_version = 1
name = "shop" # the shop

# Customers of the shop.
[tables.customer]
display_name = "Customer"
primary_key = ["id"]

[tables.customer.fields.id]
type = "integer" # surrogate key
identity = true
"#;

#[test]
fn add_table_appends_it_and_keeps_hand_written_comments() {
    let dir = project(&[("kpdb.toml", SINGLE)]);
    let mut s = Session::open(&dir).unwrap();
    let applied = s
        .apply(&AddTable {
            id: Some("invoice".into()),
            group: None,
            db_name: Some("Invoice".into()),
            display_name: None,
        })
        .unwrap();
    assert_eq!(applied.changed_ids, vec!["invoice".to_string()]);
    let text = s.file_text("kpdb.toml").unwrap();
    let expected = format!("{SINGLE}\n[tables.invoice]\ndb_name = \"Invoice\"\n");
    assert_eq!(text, expected);
    assert!(s.project().manifest.tables.contains_key("invoice"));
    // nothing on disk until saved
    assert_eq!(read(&dir, "kpdb.toml"), SINGLE);
}

const WITH_FK: &str = r#"format_version = 1

[tables.customer]
primary_key = ["id"]

[tables.customer.fields.id]
type = "integer"

# Invoices point at customers.
[tables.invoice]
primary_key = ["id"]

[tables.invoice.fields.id]
type = "integer"

[tables.invoice.fields.customer_id]
type = "integer"

[tables.invoice.foreign_keys.fk_customer]
fields = ["customer_id"]
references = "customer"
"#;

#[test]
fn a_command_that_creates_a_structural_error_is_rejected_without_changes() {
    let dir = project(&[("kpdb.toml", WITH_FK)]);
    let mut s = Session::open(&dir).unwrap();
    let err = s
        .apply(&DeleteTable {
            id: "customer".into(),
        })
        .unwrap_err();
    assert!(err.diagnostics.iter().any(|d| d.code == "KP0105"));
    assert_eq!(s.file_text("kpdb.toml").unwrap(), WITH_FK);
    assert!(s.project().manifest.tables.contains_key("customer"));
    assert!(!s.can_undo());
    // an unreferenced Table can go, and comes back on undo
    s.apply(&DeleteTable {
        id: "invoice".into(),
    })
    .unwrap();
    assert!(!s.project().manifest.tables.contains_key("invoice"));
    assert!(!s.file_text("kpdb.toml").unwrap().contains("Invoices point"));
    s.undo().unwrap();
    assert_eq!(s.file_text("kpdb.toml").unwrap(), WITH_FK);
}

#[test]
fn save_writes_atomically_and_refuses_to_overwrite_an_external_change() {
    let dir = project(&[("kpdb.toml", SINGLE)]);
    let mut s = Session::open(&dir).unwrap();
    assert!(!s.is_dirty());
    s.apply(&add("invoice")).unwrap();
    assert!(s.is_dirty());
    assert_eq!(s.save().unwrap(), vec!["kpdb.toml".to_string()]);
    assert!(!s.is_dirty());
    assert_eq!(read(&dir, "kpdb.toml"), s.file_text("kpdb.toml").unwrap());
    let names: Vec<_> = fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names, vec!["kpdb.toml".to_string()], "no temp files left");
    assert!(s.save().unwrap().is_empty(), "nothing changed, nothing written");

    // someone else edits the file; our next save must not clobber it
    s.apply(&add("payment")).unwrap();
    let theirs = format!("{SINGLE}\n# edited elsewhere\n");
    fs::write(dir.join("kpdb.toml"), &theirs).unwrap();
    assert_eq!(s.changed_on_disk(), vec!["kpdb.toml".to_string()]);
    match s.save() {
        Err(SaveError::ChangedOnDisk(files)) => assert_eq!(files, vec!["kpdb.toml".to_string()]),
        other => panic!("expected ChangedOnDisk, got {other:?}"),
    }
    assert_eq!(read(&dir, "kpdb.toml"), theirs);
    // confirmed overwrite goes through
    s.save_overwriting().unwrap();
    assert_eq!(read(&dir, "kpdb.toml"), s.file_text("kpdb.toml").unwrap());
}

#[test]
fn undo_works_across_a_save_and_an_external_reload_clears_it() {
    let dir = project(&[("kpdb.toml", SINGLE)]);
    let mut s = Session::open(&dir).unwrap();
    s.apply(&add("invoice")).unwrap();
    s.save().unwrap();
    s.undo().unwrap();
    assert!(s.is_dirty(), "undoing past a save makes the file dirty again");
    s.save().unwrap();
    assert_eq!(read(&dir, "kpdb.toml"), SINGLE);
    assert!(s.can_redo());

    s.apply(&add("payment")).unwrap();
    let theirs = format!("{SINGLE}\n[tables.agent_made]\n");
    fs::write(dir.join("kpdb.toml"), &theirs).unwrap();
    s.reload().unwrap();
    assert_eq!(s.file_text("kpdb.toml").unwrap(), theirs);
    assert!(s.project().manifest.tables.contains_key("agent_made"));
    assert!(!s.can_undo() && !s.can_redo());
    assert!(!s.is_dirty());
}

const SPLIT_MANIFEST: &str = r#"format_version = 1
name = "shop"

[order]
tables = ["customer", "audit_log"]

# Lives at the root.
[tables.audit_log]
comment = "root"
"#;

const SALES: &str = r#"display_name = "Sales"

[tables.customer]
primary_key = ["id"]

[tables.customer.fields.id]
type = "integer"
"#;

const BILLING: &str = r#"display_name = "Billing" # money
"#;

fn split_project() -> PathBuf {
    project(&[
        ("kpdb.toml", SPLIT_MANIFEST),
        ("sales/group.toml", SALES),
        ("billing/group.toml", BILLING),
    ])
}

fn mtime(dir: &Path, name: &str) -> std::time::SystemTime {
    fs::metadata(dir.join(name)).unwrap().modified().unwrap()
}

#[test]
fn in_a_split_project_a_new_table_goes_into_its_groups_file_only() {
    let dir = split_project();
    let mut s = Session::open(&dir).unwrap();
    s.apply(&AddTable {
        id: Some("invoice".into()),
        group: Some("billing".into()),
        db_name: Some("Invoice".into()),
        display_name: None,
    })
    .unwrap();
    assert_eq!(
        s.file_text("billing/group.toml").unwrap(),
        format!("{BILLING}\n[tables.invoice]\ndb_name = \"Invoice\"\n")
    );
    // file location is membership: no `group` key, and the model knows
    assert_eq!(
        s.project().manifest.tables["invoice"].group.as_deref(),
        Some("billing")
    );
    // the manifest's [order] list is kept in step
    assert!(s
        .file_text("kpdb.toml")
        .unwrap()
        .contains(r#"tables = ["customer", "audit_log", "invoice"]"#));

    let (m, sales, billing) = (
        mtime(&dir, "kpdb.toml"),
        mtime(&dir, "sales/group.toml"),
        mtime(&dir, "billing/group.toml"),
    );
    let mut written = s.save().unwrap();
    written.sort();
    assert_eq!(written, vec!["billing/group.toml", "kpdb.toml"]);
    assert_ne!(mtime(&dir, "billing/group.toml"), billing);
    assert_ne!(mtime(&dir, "kpdb.toml"), m);
    assert_eq!(mtime(&dir, "sales/group.toml"), sales, "untouched file");
    // reopening from disk sees the same Project
    let reopened = kpdb_core::open(&dir);
    assert!(!reopened.has_errors(), "{:?}", reopened.diagnostics);
    assert!(reopened.project.unwrap().manifest.tables.contains_key("invoice"));

    // unknown Group: rejected
    assert!(s
        .apply(&AddTable {
            id: Some("x".into()),
            group: Some("nope".into()),
            ..Default::default()
        })
        .is_err());
}

fn add(id: &str) -> AddTable {
    AddTable {
        id: Some(id.into()),
        ..Default::default()
    }
}

#[test]
fn undo_restores_the_exact_bytes_and_redo_reapplies() {
    let dir = project(&[("kpdb.toml", SINGLE)]);
    let mut s = Session::open(&dir).unwrap();
    s.apply(&add("invoice")).unwrap();
    let edited = s.file_text("kpdb.toml").unwrap().to_string();
    assert!(s.undo().unwrap());
    assert_eq!(s.file_text("kpdb.toml").unwrap(), SINGLE);
    assert!(!s.project().manifest.tables.contains_key("invoice"));
    assert!(!s.undo().unwrap(), "nothing left to undo");
    assert!(s.redo().unwrap());
    assert_eq!(s.file_text("kpdb.toml").unwrap(), edited);
    assert!(s.project().manifest.tables.contains_key("invoice"));
}

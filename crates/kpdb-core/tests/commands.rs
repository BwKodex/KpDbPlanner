//! Seam: the command layer's `Session` API (open, apply, undo, save) against
//! Projects in temporary folders. Files are compared as bytes.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use kpdb_core::command::{
    AddField, AddTable, DeleteField, DeleteTable, EditField, EditTable, FieldEdit, IdReservations,
    SaveError, Session, TableEdit,
};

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
    assert!(
        s.save().unwrap().is_empty(),
        "nothing changed, nothing written"
    );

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
    assert!(
        s.is_dirty(),
        "undoing past a save makes the file dirty again"
    );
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
    assert!(reopened
        .project
        .unwrap()
        .manifest
        .tables
        .contains_key("invoice"));

    // unknown Group: rejected
    assert!(s
        .apply(&AddTable {
            id: Some("x".into()),
            group: Some("nope".into()),
            ..Default::default()
        })
        .is_err());
}

struct Reserved;

impl IdReservations for Reserved {
    fn references(&self, id: &str) -> Vec<String> {
        if id == "invoice_line" {
            vec![r#"Layout "billing""#.to_string()]
        } else {
            Vec::new()
        }
    }
}

#[test]
fn a_new_ids_default_comes_from_the_db_name_and_warns_when_still_referenced() {
    let dir = project(&[("kpdb.toml", SINGLE)]);
    let mut s = Session::open(&dir).unwrap();
    let new = |db: &str| AddTable {
        db_name: Some(db.into()),
        ..Default::default()
    };
    // nothing refers to it yet: no warning
    let a = s.apply(&new("Invoice Line")).unwrap();
    assert_eq!(a.changed_ids, vec!["invoice_line"]);
    assert!(a.warnings.is_empty());
    // the same db name again gets a unique Id
    let b = s.apply(&new("Invoice Line")).unwrap();
    assert_eq!(b.changed_ids, vec!["invoice_line_2"]);
    assert_eq!(s.suggest_id("Customer"), "customer_2");

    s.undo().unwrap();
    s.undo().unwrap();
    s.set_reservations(Box::new(Reserved));
    let c = s.apply(&new("Invoice Line")).unwrap();
    assert_eq!(c.changed_ids, vec!["invoice_line"]);
    assert_eq!(c.warnings.len(), 1);
    assert_eq!(c.warnings[0].code, "KP0600");
    assert!(c.warnings[0].message.contains(r#"Layout "billing""#));
    // a warning never blocks: the Table is in
    assert!(s.project().manifest.tables.contains_key("invoice_line"));
}

#[test]
fn edit_table_and_fields_change_only_what_was_asked() {
    let dir = project(&[("kpdb.toml", SINGLE)]);
    let mut s = Session::open(&dir).unwrap();
    s.apply(&EditTable {
        id: "customer".into(),
        edits: vec![
            TableEdit::DisplayName(Some("Client".into())),
            TableEdit::Comment(Some("Who pays".into())),
        ],
    })
    .unwrap();
    s.apply(&EditField {
        table: "customer".into(),
        id: "id".into(),
        edits: vec![FieldEdit::Type("uuid".into()), FieldEdit::Identity(false)],
    })
    .unwrap();
    s.apply(&AddField {
        table: "customer".into(),
        id: "email".into(),
        ty: "string".into(),
        edits: vec![FieldEdit::Length(Some(255)), FieldEdit::Nullable(true)],
    })
    .unwrap();
    let want = r#"format_version = 1
name = "shop" # the shop

# Customers of the shop.
[tables.customer]
display_name = "Client"
primary_key = ["id"]
comment = "Who pays"

[tables.customer.fields.id]
type = "uuid" # surrogate key

[tables.customer.fields.email]
type = "string"
length = 255
nullable = true
"#;
    assert_eq!(s.file_text("kpdb.toml").unwrap(), want);
    let f = &s.project().manifest.tables["customer"].fields;
    assert_eq!(f.keys().collect::<Vec<_>>(), ["id", "email"]);

    // a Field that a key names cannot be deleted; a free one can
    let err = s
        .apply(&DeleteField {
            table: "customer".into(),
            id: "id".into(),
        })
        .unwrap_err();
    assert!(err.diagnostics.iter().any(|d| d.code == "KP0104"));
    s.apply(&DeleteField {
        table: "customer".into(),
        id: "email".into(),
    })
    .unwrap();
    assert!(!s.file_text("kpdb.toml").unwrap().contains("email"));
    // unknown targets and duplicates are refused
    assert!(s
        .apply(&EditField {
            table: "customer".into(),
            id: "nope".into(),
            edits: vec![]
        })
        .is_err());
    assert!(s
        .apply(&AddField {
            table: "customer".into(),
            id: "id".into(),
            ty: "uuid".into(),
            edits: vec![]
        })
        .is_err());
}

#[test]
fn field_commands_work_in_a_split_projects_group_file() {
    let dir = split_project();
    let mut s = Session::open(&dir).unwrap();
    s.apply(&AddField {
        table: "customer".into(),
        id: "email".into(),
        ty: "string".into(),
        edits: vec![],
    })
    .unwrap();
    assert!(s
        .file_text("sales/group.toml")
        .unwrap()
        .ends_with("\n[tables.customer.fields.email]\ntype = \"string\"\n"));
    assert_eq!(s.save().unwrap(), vec!["sales/group.toml"]);
}

#[test]
fn a_run_of_commands_with_the_same_key_is_one_undo_step() {
    let dir = project(&[("kpdb.toml", SINGLE)]);
    let mut s = Session::open(&dir).unwrap();
    let rename = |n: &str| EditTable {
        id: "customer".into(),
        edits: vec![TableEdit::DisplayName(Some(n.into()))],
    };
    // e.g. typing, or later a drag: many commands, one key
    for n in ["C", "Cu", "Cus"] {
        s.apply_coalescing(&rename(n), "customer/display_name")
            .unwrap();
    }
    s.undo().unwrap();
    assert_eq!(s.file_text("kpdb.toml").unwrap(), SINGLE);
    assert!(!s.can_undo());
    s.redo().unwrap();
    assert!(s
        .file_text("kpdb.toml")
        .unwrap()
        .contains(r#"display_name = "Cus""#));

    // an unkeyed command in between, or ending the run, starts a new step
    s.apply_coalescing(&rename("Cust"), "k").unwrap();
    s.apply(&add("invoice")).unwrap();
    s.apply_coalescing(&rename("Custo"), "k").unwrap();
    s.end_coalescing();
    s.apply_coalescing(&rename("Custom"), "k").unwrap();
    let mut steps = 0;
    while s.undo().unwrap() {
        steps += 1;
    }
    assert_eq!(steps, 5);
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

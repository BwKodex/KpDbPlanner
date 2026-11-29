//! Seam: the command layer's `Session` API (open, apply, undo, save) against
//! Projects in temporary folders. Files are compared as bytes.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use kpdb_core::command::{AddTable, Session};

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

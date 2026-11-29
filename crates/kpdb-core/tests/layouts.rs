//! Seam: `Session` (open, layout, apply, undo, save) against Projects in
//! temporary folders, with Layout files under `layouts/`.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use kpdb_core::command::Session;

static N: AtomicU32 = AtomicU32::new(0);

fn project(files: &[(&str, &str)]) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "kpdb-layout-{}-{}",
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

#[allow(dead_code)]
fn read(dir: &Path, name: &str) -> String {
    fs::read_to_string(dir.join(name)).unwrap()
}

const TWO_TABLES: &str = r#"format_version = 1

[tables.customer]
primary_key = ["id"]

[tables.customer.fields.id]
type = "integer"

[tables.invoice]

[tables.invoice.fields.id]
type = "integer"

[tables.invoice.fields.customer_id]
type = "integer"
"#;

#[test]
fn objects_without_entries_are_auto_placed_without_dirtying_anything() {
    let dir = project(&[("kpdb.toml", TWO_TABLES)]);
    let s = Session::open(&dir).unwrap();
    let l = s.layout();
    let c = &l.nodes["customer"];
    let i = &l.nodes["invoice"];
    assert!(!c.stored && !i.stored);
    assert_eq!((c.x, c.y), (0, 0));
    assert!(
        i.x > c.x && i.y == c.y,
        "second table goes right of the first"
    );
    assert_eq!((c.x % 8, c.y % 8, i.x % 8, i.y % 8), (0, 0, 0, 0));
    assert!(!s.is_dirty());
    assert!(!dir.join("layouts").exists());
}

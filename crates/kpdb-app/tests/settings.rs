//! Seam: the app settings store (per-user, outside every Project).

use kpdb_app::AppSettings;
use serde_json::json;

fn path(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("kpdb-settings-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir.join("nested").join("settings.json")
}

#[test]
fn values_persist_across_opens_and_creating_the_folder_is_automatic() {
    let p = path("persist");
    let s = AppSettings::open(&p);
    assert_eq!(s.get("autosave"), None);
    s.set("autosave", json!(true)).unwrap();
    s.set("terminal.presets", json!([{"name": "x"}])).unwrap();
    let again = AppSettings::open(&p);
    assert_eq!(again.get("autosave"), Some(json!(true)));
    assert_eq!(again.get("terminal.presets"), Some(json!([{"name": "x"}])));
}

#[test]
fn a_corrupt_file_reads_as_empty_and_is_replaced_on_the_next_write() {
    let p = path("corrupt");
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(&p, "{ not json").unwrap();
    let s = AppSettings::open(&p);
    assert_eq!(s.get("autosave"), None);
    s.set("autosave", json!(false)).unwrap();
    assert_eq!(AppSettings::open(&p).get("autosave"), Some(json!(false)));
}

#[test]
fn an_in_memory_store_never_touches_the_disk() {
    let s = AppSettings::in_memory();
    s.set("a", json!(1)).unwrap();
    assert_eq!(s.get("a"), Some(json!(1)));
}

//! The app-settings store: a generic JSON file in the OS config directory,
//! never inside a Project.

use kpdb_app::settings::Settings;

fn temp(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("kpdb-settings-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    d.join("settings.json")
}

#[test]
fn a_value_set_is_read_back_after_reopening_the_file() {
    let path = temp("roundtrip");
    let s = Settings::open(&path);
    assert_eq!(s.get::<Vec<String>>("things"), None);
    s.set("things", &vec!["a".to_string()]).unwrap();
    let again = Settings::open(&path);
    assert_eq!(
        again.get::<Vec<String>>("things"),
        Some(vec!["a".to_string()])
    );
}

#[test]
fn a_corrupt_file_reads_as_empty_and_is_replaced_on_the_next_set() {
    let path = temp("corrupt");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, "not json").unwrap();
    let s = Settings::open(&path);
    assert_eq!(s.get::<u32>("n"), None);
    s.set("n", &3u32).unwrap();
    assert_eq!(Settings::open(&path).get::<u32>("n"), Some(3));
}

#[test]
fn other_keys_survive_a_set_and_remove() {
    let path = temp("keys");
    let s = Settings::open(&path);
    s.set("a", &1u32).unwrap();
    s.set("b", &2u32).unwrap();
    s.remove("a").unwrap();
    let s = Settings::open(&path);
    assert_eq!((s.get::<u32>("a"), s.get::<u32>("b")), (None, Some(2)));
}

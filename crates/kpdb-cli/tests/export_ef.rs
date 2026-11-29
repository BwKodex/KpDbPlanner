//! `kpdb export ef` behaviours that a single golden run cannot show:
//! re-running, hand-written partial files and invalid Projects.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/golden")
        .join(name)
        .join("project")
}

fn scratch(name: &str, case: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("kpdb-export-{}-{case}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    fs::copy(fixture(name).join("kpdb.toml"), dir.join("kpdb.toml")).unwrap();
    dir
}

fn kpdb(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_kpdb"))
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap()
}

fn stdout(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).into_owned()
}

fn modified(dir: &Path) -> Vec<std::time::SystemTime> {
    let mut out = Vec::new();
    fn walk(d: &Path, out: &mut Vec<std::time::SystemTime>) {
        let mut entries: Vec<_> = fs::read_dir(d)
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect();
        entries.sort();
        for p in entries {
            if p.is_dir() {
                walk(&p, out);
            } else {
                out.push(fs::metadata(&p).unwrap().modified().unwrap());
            }
        }
    }
    walk(dir, &mut out);
    out
}

#[test]
fn rerun_without_changes_writes_nothing() {
    let dir = scratch("export-ef-groups-views", "rerun");
    let first = kpdb(&dir, &["export", "ef"]);
    assert!(stdout(&first).contains("10 files written, 0 unchanged"));
    let before = modified(&dir.join("ef"));

    let second = kpdb(&dir, &["export", "ef"]);
    assert!(stdout(&second).contains("0 files written, 10 unchanged"));
    assert_eq!(before, modified(&dir.join("ef")), "files were rewritten");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn hand_written_partial_files_survive_a_change_and_rerun() {
    let dir = scratch("export-ef-types", "partial");
    kpdb(&dir, &["export", "ef"]);
    let mine = dir.join("ef/Customer.cs");
    fs::write(
        &mine,
        "public partial class Customer { public int Mine; }\n",
    )
    .unwrap();

    let manifest = fs::read_to_string(dir.join("kpdb.toml")).unwrap();
    fs::write(
        dir.join("kpdb.toml"),
        manifest.replace("length = 100", "length = 120"),
    )
    .unwrap();
    let again = kpdb(&dir, &["export", "ef"]);

    assert!(stdout(&again).contains("1 files written"));
    assert_eq!(
        fs::read_to_string(&mine).unwrap(),
        "public partial class Customer { public int Mine; }\n"
    );
    let config = fs::read_to_string(dir.join("ef/CustomerConfiguration.g.cs")).unwrap();
    assert!(config.contains(".HasMaxLength(120)"));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn invalid_project_is_not_exported() {
    let dir = scratch("export-ef-types", "invalid");
    let manifest = fs::read_to_string(dir.join("kpdb.toml")).unwrap();
    fs::write(
        dir.join("kpdb.toml"),
        manifest.replace("primary_key = [\"id\"]", "primary_key = [\"nope\"]"),
    )
    .unwrap();
    let out = kpdb(&dir, &["export", "ef"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(stdout(&out).contains("KP0104"));
    assert!(!dir.join("ef").exists());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn split_project_exports_like_single() {
    let dir = scratch("export-ef-groups-views", "split");
    assert_eq!(
        kpdb(&dir, &["convert", "--to", "split"]).status.code(),
        Some(0)
    );
    let split = kpdb(&dir, &["export", "ef", "--out", "split-out"]);
    assert!(stdout(&split).contains("10 files written"));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn renamed_db_names_are_reported_on_the_next_export() {
    let dir = scratch("export-ef-types", "renamed");
    assert_eq!(kpdb(&dir, &["export", "ef"]).status.code(), Some(0));
    let manifest = fs::read_to_string(dir.join("kpdb.toml")).unwrap();
    fs::write(
        dir.join("kpdb.toml"),
        manifest
            .replace("db_name = \"Customers\"", "db_name = \"Clients\"")
            .replace("db_name = \"CustomerId\"", "db_name = \"ClientId\""),
    )
    .unwrap();
    let out = stdout(&kpdb(&dir, &["export", "ef"]));
    assert!(
        out.contains("warning[KP0764]: table `customer` renamed from `Customers` to `Clients`"),
        "{out}"
    );
    assert!(
        out.contains("field `customer.id` renamed from `CustomerId` to `ClientId`"),
        "{out}"
    );

    // unchanged names report nothing
    let again = stdout(&kpdb(&dir, &["export", "ef"]));
    assert!(!again.contains("renamed"), "{again}");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_first_export_reports_no_renames() {
    let dir = scratch("export-ef-types", "first");
    let out = stdout(&kpdb(&dir, &["export", "ef"]));
    assert!(!out.contains("renamed"), "{out}");
    let _ = fs::remove_dir_all(&dir);
}

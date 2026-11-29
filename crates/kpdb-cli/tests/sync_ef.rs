//! `kpdb sync ef`: a three-way merge between the Project, the EF code and
//! the stored Baseline, against a Project folder and an EF folder whose
//! entities and configuration are generated (`*.g.cs`, fully owned).
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

const MANIFEST: &str = r#"format_version = 1
name = "shop"

[tables.customer]
primary_key = ["id"]

[tables.customer.fields.id]
type = "integer"
identity = true

[tables.customer.fields.name]
type = "string"
length = 40

[tables.customer.fields.email]
type = "string"
length = 80
nullable = true

[tables.invoice]
primary_key = ["id"]

[tables.invoice.fields.id]
type = "integer"
identity = true

[tables.invoice.fields.customer_id]
type = "integer"

[tables.invoice.fields.total]
type = "decimal"
precision = 10
scale = 2

[tables.invoice.foreign_keys.fk_customer]
fields = ["customer_id"]
references = "customer"
on_delete = "cascade"
"#;

fn run(dir: &Path, args: &[&str], stdin: &str) -> (String, String, i32) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_kpdb"))
        .args(args)
        .current_dir(dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(stdin.as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    (
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
        out.status.code().unwrap(),
    )
}

/// A Project folder and, in `ef/`, the EF code exported from it.
fn project_with(manifest: &str) -> PathBuf {
    let n = N.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("kpdb-sync-ef-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("kpdb.toml"), manifest).unwrap();
    let (out, err, code) = run(&dir, &["export", "ef", "--out", "ef"], "");
    assert_eq!(code, 0, "{out}{err}");
    dir
}

fn project() -> PathBuf {
    project_with(MANIFEST)
}

fn manifest(dir: &Path) -> String {
    fs::read_to_string(dir.join("kpdb.toml")).unwrap()
}

fn read(dir: &Path, rel: &str) -> String {
    fs::read_to_string(dir.join("ef").join(rel)).unwrap()
}

fn sync(dir: &Path, extra: &[&str]) -> (String, String, i32) {
    let mut args: Vec<&str> = vec!["sync", "ef", "--path", "ef"];
    args.extend_from_slice(extra);
    run(dir, &args, "")
}

#[test]
fn a_project_and_code_in_agreement_have_nothing_to_sync() {
    let dir = project();
    let (out, err, code) = sync(&dir, &["--check"]);
    assert_eq!(code, 0, "{out}{err}");
    assert!(out.contains("Nothing to sync"), "{out}");
    assert!(!dir.join("sync/ef.sync.toml").exists());
    // applying records the Baseline and nothing else
    let before = (manifest(&dir), read(&dir, "Customer.g.cs"));
    let (out, err, code) = sync(&dir, &["--yes"]);
    assert_eq!(code, 0, "{out}{err}");
    assert!(dir.join("sync/ef.sync.toml").is_file(), "{out}");
    assert_eq!((manifest(&dir), read(&dir, "Customer.g.cs")), before);
}

/// A synced pair: Baseline recorded, nothing pending.
fn synced() -> PathBuf {
    let dir = project();
    let (out, err, code) = sync(&dir, &["--yes"]);
    assert_eq!(code, 0, "{out}{err}");
    dir
}

fn edit_code(dir: &Path, rel: &str, from: &str, to: &str) {
    let text = read(dir, rel);
    assert!(text.contains(from), "`{from}` not in {rel}");
    fs::write(dir.join("ef").join(rel), text.replace(from, to)).unwrap();
}

fn edit_project(dir: &Path, from: &str, to: &str) {
    let text = manifest(dir);
    assert!(text.contains(from), "`{from}` not in the manifest");
    fs::write(dir.join("kpdb.toml"), text.replace(from, to)).unwrap();
}

#[test]
fn a_change_made_in_an_owned_file_reaches_the_project() {
    let dir = synced();
    edit_code(
        &dir,
        "CustomerConfiguration.g.cs",
        "HasMaxLength(40)",
        "HasMaxLength(60)",
    );
    let (out, err, status) = sync(&dir, &["--check"]);
    assert_eq!(status, 0, "{out}{err}");
    assert!(out.contains("length: 40 -> 60"), "{out}");
    assert!(
        manifest(&dir).contains("length = 40"),
        "check writes nothing"
    );
    let (out, err, status) = sync(&dir, &["--yes"]);
    assert_eq!(status, 0, "{out}{err}");
    assert!(manifest(&dir).contains("length = 60"));
    // the owned file is regenerated from the merged Project
    assert!(read(&dir, "CustomerConfiguration.g.cs").contains("HasMaxLength(60)"));
    let (out, _, _) = sync(&dir, &["--check"]);
    assert!(out.contains("Nothing to sync"), "{out}");
}

//! `kpdb sync django`: a three-way merge between the Project, the code and
//! the stored Baseline, against a Project folder and a Django folder.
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

/// A Project folder and, in `web/`, the Django code exported from it.
fn project() -> PathBuf {
    let n = N.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("kpdb-sync-dj-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("kpdb.toml"), MANIFEST).unwrap();
    let (out, err, code) = run(&dir, &["export", "django", "--out", "web"], "");
    assert_eq!(code, 0, "{out}{err}");
    dir
}

fn models(dir: &Path) -> String {
    fs::read_to_string(dir.join("web/core/models.py")).unwrap()
}

fn manifest(dir: &Path) -> String {
    fs::read_to_string(dir.join("kpdb.toml")).unwrap()
}

const SYNC: [&str; 3] = ["sync", "django", "--path"];

fn sync(dir: &Path, extra: &[&str]) -> (String, String, i32) {
    let mut args: Vec<&str> = SYNC.to_vec();
    args.push("web");
    args.extend_from_slice(extra);
    run(dir, &args, "")
}

#[test]
fn a_project_and_code_in_agreement_have_nothing_to_sync() {
    let dir = project();
    let (out, err, code) = sync(&dir, &["--check"]);
    assert_eq!(code, 0, "{out}{err}");
    assert!(out.contains("Nothing to sync"), "{out}");
    assert!(!dir.join("sync/django.sync.toml").exists());
    // applying records the Baseline and nothing else
    let before = (manifest(&dir), models(&dir));
    let (out, err, code) = sync(&dir, &["--yes"]);
    assert_eq!(code, 0, "{out}{err}");
    assert!(dir.join("sync/django.sync.toml").is_file(), "{out}");
    assert_eq!((manifest(&dir), models(&dir)), before);
}

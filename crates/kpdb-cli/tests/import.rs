//! `kpdb import` confirmation flow (the golden cases cover `--yes`,
//! `--check` and `--json`).
use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

fn project() -> std::path::PathBuf {
    let n = N.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("kpdb-import-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("db")).unwrap();
    fs::write(
        dir.join("kpdb.toml"),
        "format_version = 1\n\n[sources.s]\nkind = \"ddl\"\ndialect = \"postgresql\"\npath = \"db\"\n",
    )
    .unwrap();
    fs::write(
        dir.join("db/a.sql"),
        "CREATE TABLE public.t (id int PRIMARY KEY);\n",
    )
    .unwrap();
    dir
}

fn run(dir: &Path, args: &[&str], stdin: &str) -> (String, i32) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_kpdb"))
        .args(args)
        .current_dir(dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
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
        out.status.code().unwrap(),
    )
}

#[test]
fn answering_no_writes_nothing_and_yes_applies() {
    let dir = project();
    let (out, code) = run(&dir, &["import", "s"], "n\n");
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("Not applied."));
    assert!(!dir.join("sync").exists());
    assert!(!fs::read_to_string(dir.join("kpdb.toml"))
        .unwrap()
        .contains("[tables"));

    let (out, code) = run(&dir, &["import", "s"], "y\n");
    assert_eq!(code, 0, "{out}");
    assert!(fs::read_to_string(dir.join("kpdb.toml"))
        .unwrap()
        .contains("[tables.t]"));
    assert!(dir.join("sync/s.baseline.toml").is_file());
}

#[test]
fn json_without_yes_never_applies() {
    let dir = project();
    let (out, code) = run(&dir, &["import", "s", "--json"], "y\n");
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("\"applied\": false"));
    assert!(!dir.join("sync").exists());
}

#[test]
fn an_unknown_source_is_an_error() {
    let dir = project();
    let (out, code) = run(&dir, &["import", "nope"], "");
    assert_eq!(code, 1);
    assert!(out.contains("KP1104"));
}

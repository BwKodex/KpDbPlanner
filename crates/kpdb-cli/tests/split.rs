//! Single-file and split storage are two encodings of one Project: the same
//! fixture in both forms must validate, list and show identically, and
//! conversion between them must be lossless.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

pub fn golden(case: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/golden")
        .join(case)
        .join("project")
}

pub fn kpdb(dir: &Path, args: &[&str]) -> (String, i32) {
    let out = Command::new(env!("CARGO_BIN_EXE_kpdb"))
        .args(args)
        .current_dir(dir)
        .output()
        .expect("run kpdb");
    (
        String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n"),
        out.status.code().expect("exit code"),
    )
}

/// A fresh copy of a fixture in a unique temp directory.
pub fn scratch(case: &str, tag: &str) -> PathBuf {
    let dst = std::env::temp_dir().join(format!("kpdb-test-{}-{tag}", std::process::id()));
    let _ = fs::remove_dir_all(&dst);
    copy_tree(&golden(case), &dst);
    dst
}

pub fn copy_tree(src: &Path, dst: &Path) {
    fs::create_dir_all(dst).unwrap();
    for e in fs::read_dir(src).unwrap() {
        let e = e.unwrap();
        let to = dst.join(e.file_name());
        if e.file_type().unwrap().is_dir() {
            copy_tree(&e.path(), &to);
        } else {
            fs::copy(e.path(), to).unwrap();
        }
    }
}

/// Every file under `dir`, as (relative path, content), sorted.
pub fn read_tree(dir: &Path) -> Vec<(String, String)> {
    fn walk(base: &Path, dir: &Path, out: &mut Vec<(String, String)>) {
        for e in fs::read_dir(dir).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() {
                walk(base, &p, out);
            } else {
                let rel = p.strip_prefix(base).unwrap().to_string_lossy().into_owned();
                out.push((rel, fs::read_to_string(&p).unwrap()));
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, dir, &mut out);
    out.sort();
    out
}

#[test]
fn same_fixture_reads_identically_in_both_forms() {
    let single = golden("list");
    let split = golden("list-split");
    for args in [
        vec!["validate"],
        vec!["list"],
        vec!["list", "--json"],
        vec!["show", "customer"],
        vec!["show", "invoice", "--json"],
        vec!["show", "audit_log"],
        vec!["show", "sales", "--json"],
        vec!["show", "invoicing"],
    ] {
        assert_eq!(
            kpdb(&single, &args),
            kpdb(&split, &args),
            "`kpdb {}` differs between single-file and split storage",
            args.join(" ")
        );
    }
}

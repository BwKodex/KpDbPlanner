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
                // `/` on every OS: callers look files up by `sales/group.toml`
                let rel = p
                    .strip_prefix(base)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/");
                out.push((format!("{rel}/"), String::new()));
                walk(base, &p, out);
            } else {
                let rel = p
                    .strip_prefix(base)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/");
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

#[test]
fn conversion_round_trips_losslessly() {
    for case in [
        "list",
        "convert-roundtrip",
        "show-group-objects",
        "list-objects",
    ] {
        let dir = scratch(case, &format!("rt-{case}"));
        let original = read_tree(&dir);
        let list_before = kpdb(&dir, &["list", "--json"]);
        assert_eq!(list_before.1, 0, "{case} must be a valid fixture");

        let (_, code) = kpdb(&dir, &["convert", "--to", "split"]);
        assert_eq!(code, 0, "{case}: convert --to split");
        assert!(
            read_tree(&dir)
                .iter()
                .any(|(p, _)| p.ends_with("group.toml")),
            "{case}: split storage has Group files"
        );
        assert_eq!(
            kpdb(&dir, &["list", "--json"]),
            list_before,
            "{case}: split lists like the original"
        );
        assert_eq!(kpdb(&dir, &["validate"]).1, 0, "{case}: split validates");

        let (_, code) = kpdb(&dir, &["convert", "--to", "single"]);
        assert_eq!(code, 0, "{case}: convert --to single");
        assert_eq!(read_tree(&dir), original, "{case}: round trip is lossless");
        let _ = fs::remove_dir_all(&dir);
    }
}

#[test]
fn split_files_keep_comments_with_their_tables() {
    let dir = scratch("convert-roundtrip", "comments");
    kpdb(&dir, &["convert", "--to", "split"]);
    let tree = read_tree(&dir);
    let file = |p: &str| {
        tree.iter()
            .find(|(n, _)| n == p)
            .unwrap_or_else(|| panic!("{p} missing"))
            .1
            .clone()
    };
    let sales = file("sales/group.toml");
    assert!(
        sales.starts_with("# The sales area.\ndisplay_name = \"Sales\""),
        "{sales}"
    );
    assert!(sales.contains("# The customer table.\n[tables.customer]"));
    assert!(sales.contains("primary_key = [\"id\"]  # surrogate key"));
    assert!(file("sales/billing/group.toml").starts_with("# Billing lives inside sales.\n"));
    assert!(
        !sales.contains("group = "),
        "membership is location, not a key"
    );
    assert!(
        file("kpdb.toml").contains("[order]"),
        "ordering is recorded"
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn convert_refuses_an_invalid_project_and_changes_nothing() {
    let dir = scratch("validate-invalid", "invalid");
    let original = read_tree(&dir);
    let (out, code) = kpdb(&dir, &["convert", "--to", "split"]);
    assert_eq!(code, 1, "{out}");
    assert_eq!(read_tree(&dir), original);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn convert_refuses_when_already_in_the_requested_form() {
    let dir = scratch("list-split", "already");
    let (out, code) = kpdb(&dir, &["convert", "--to", "split"]);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("already split"), "{out}");
    let _ = fs::remove_dir_all(&dir);
}

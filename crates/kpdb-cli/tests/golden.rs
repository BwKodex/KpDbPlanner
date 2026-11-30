//! Golden-fixture harness (seam 1: the `kpdb` CLI against a Project folder).
//!
//! Each case is a directory under `tests/golden/`:
//!
//! ```text
//! <case>/args      CLI arguments, whitespace separated (one line)
//! <case>/project/  the Project folder; the CLI runs with this as its cwd
//! <case>/stdout    expected standard output
//! <case>/exit      expected exit code
//! <case>/expected/ optional: the Project folder as it must look afterwards
//! <case>/env       optional: `KEY=VALUE` lines set for the CLI process
//! ```
//!
//! The CLI runs in a scratch copy of `project/`, so commands that write
//! (`convert`) never touch the fixture.
//!
//! Run with `BLESS=1 cargo test` to (re)write `stdout` and `exit` from the
//! actual output; review the diff before committing.

use std::fs;
use std::path::Path;
use std::process::Command;

fn copy_tree(src: &Path, dst: &Path) {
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

/// Every file under `dir` as (relative path, content), sorted.
fn read_tree(dir: &Path) -> Vec<(String, String)> {
    fn walk(base: &Path, dir: &Path, out: &mut Vec<(String, String)>) {
        for e in fs::read_dir(dir).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() {
                let rel = p.strip_prefix(base).unwrap().to_string_lossy().into_owned();
                out.push((format!("{rel}/"), String::new()));
                walk(base, &p, out);
            } else {
                let rel = p.strip_prefix(base).unwrap().to_string_lossy().into_owned();
                out.push((rel, normalize(&fs::read(&p).unwrap())));
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, dir, &mut out);
    out.sort();
    out
}

fn normalize(s: &[u8]) -> String {
    String::from_utf8_lossy(s).replace("\r\n", "\n")
}

#[test]
fn golden_cases() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden");
    let bless = std::env::var_os("BLESS").is_some();
    let mut cases: Vec<_> = fs::read_dir(&root)
        .expect("tests/golden exists")
        .map(|e| e.unwrap().path())
        .filter(|p| p.is_dir())
        .collect();
    cases.sort();
    assert!(!cases.is_empty(), "no golden cases found");

    let mut failures = Vec::new();
    for case in &cases {
        let name = case.file_name().unwrap().to_string_lossy().into_owned();
        let args = fs::read_to_string(case.join("args")).expect("args file");
        let work = std::env::temp_dir().join(format!("kpdb-golden-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&work);
        copy_tree(&case.join("project"), &work);
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_kpdb"));
        cmd.args(args.split_whitespace()).current_dir(&work);
        if let Ok(env) = fs::read_to_string(case.join("env")) {
            for (k, v) in env.lines().filter_map(|l| l.split_once('=')) {
                cmd.env(k, v);
            }
        }
        let out = cmd.output().expect("run kpdb");
        let stdout = normalize(&out.stdout);
        let exit = out.status.code().expect("exit code").to_string();

        let expected_dir = case.join("expected");
        if bless {
            if expected_dir.exists() {
                fs::remove_dir_all(&expected_dir).unwrap();
                copy_tree(&work, &expected_dir);
            }
            fs::write(case.join("stdout"), &stdout).unwrap();
            fs::write(case.join("exit"), format!("{exit}\n")).unwrap();
            let _ = fs::remove_dir_all(&work);
            continue;
        }
        if expected_dir.exists() && read_tree(&work) != read_tree(&expected_dir) {
            failures.push(format!(
                "{name}: resulting Project folder differs from expected/\n--- expected\n{:?}\n--- actual\n{:?}",
                read_tree(&expected_dir),
                read_tree(&work)
            ));
        }
        let _ = fs::remove_dir_all(&work);
        let want_stdout = normalize(&fs::read(case.join("stdout")).expect("stdout file"));
        let want_exit = fs::read_to_string(case.join("exit")).expect("exit file");
        if stdout != want_stdout {
            failures.push(format!(
                "{name}: stdout differs\n--- expected\n{want_stdout}--- actual\n{stdout}"
            ));
        }
        if exit != want_exit.trim() {
            failures.push(format!(
                "{name}: exit code {exit}, expected {}",
                want_exit.trim()
            ));
        }
    }
    assert!(failures.is_empty(), "\n{}", failures.join("\n"));
}

//! Golden-fixture harness (seam 1: the `kpdb` CLI against a Project folder).
//!
//! Each case is a directory under `tests/golden/`:
//!
//! ```text
//! <case>/args      CLI arguments, whitespace separated (one line)
//! <case>/project/  the Project folder; the CLI runs with this as its cwd
//! <case>/stdout    expected standard output
//! <case>/exit      expected exit code
//! ```
//!
//! Run with `BLESS=1 cargo test` to (re)write `stdout` and `exit` from the
//! actual output; review the diff before committing.

use std::fs;
use std::path::Path;
use std::process::Command;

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
        let out = Command::new(env!("CARGO_BIN_EXE_kpdb"))
            .args(args.split_whitespace())
            .current_dir(case.join("project"))
            .output()
            .expect("run kpdb");
        let stdout = normalize(&out.stdout);
        let exit = out.status.code().expect("exit code").to_string();

        if bless {
            fs::write(case.join("stdout"), &stdout).unwrap();
            fs::write(case.join("exit"), format!("{exit}\n")).unwrap();
            continue;
        }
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

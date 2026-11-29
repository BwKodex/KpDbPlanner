//! `kpdb export jsonschema` run twice with no changes writes identical files,
//! and a second run over an existing output folder changes nothing.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn golden_project(case: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/golden")
        .join(case)
        .join("project")
}

fn export(project: &Path, out: &Path) {
    let status = Command::new(env!("CARGO_BIN_EXE_kpdb"))
        .args(["export", "jsonschema", "--out"])
        .arg(out)
        .arg("--project")
        .arg(project)
        .status()
        .expect("run kpdb");
    assert!(status.success());
}

fn snapshot(dir: &Path) -> Vec<(String, Vec<u8>)> {
    let mut files: Vec<_> = fs::read_dir(dir)
        .unwrap()
        .map(|e| {
            let p = e.unwrap().path();
            (
                p.file_name().unwrap().to_string_lossy().into_owned(),
                fs::read(&p).unwrap(),
            )
        })
        .collect();
    files.sort();
    files
}

#[test]
fn exporting_twice_produces_identical_files() {
    for case in [
        "export-jsonschema-types",
        "export-jsonschema-annotations",
        "export-jsonschema-split",
    ] {
        let base = std::env::temp_dir().join(format!("kpdb-idem-{}-{case}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let (first, second) = (base.join("a"), base.join("b"));
        export(&golden_project(case), &first);
        export(&golden_project(case), &second);
        let once = snapshot(&first);
        assert!(!once.is_empty());
        assert_eq!(once, snapshot(&second), "{case}: two runs differ");
        export(&golden_project(case), &first);
        assert_eq!(once, snapshot(&first), "{case}: re-run over output differs");
        let _ = fs::remove_dir_all(&base);
    }
}

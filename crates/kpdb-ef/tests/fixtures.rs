//! Fixture EF projects import to the expected Project content.
//!
//! Each folder under `tests/fixtures/` holds a Project manifest (`kpdb.toml`
//! with an EF Source), the C# of the EF project, and `expected/` with the
//! files importing writes (`kpdb.toml`, `sync/*.toml`) and `codes.txt`, the
//! report's Diagnostic codes in order. Run with `UPDATE_GOLDEN=1` to
//! rewrite `expected/` after an intended change.
use std::fs;
use std::path::{Path, PathBuf};

use kpdb_core::command::Session;
use kpdb_ef::plan_source;

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures")
}

fn copy_input(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for e in fs::read_dir(from).unwrap() {
        let p = e.unwrap().path();
        let name = p.file_name().unwrap();
        if name == "expected" {
            continue;
        }
        if p.is_dir() {
            copy_input(&p, &to.join(name));
        } else {
            fs::copy(&p, to.join(name)).unwrap();
        }
    }
}

fn files_under(dir: &Path, base: &Path, out: &mut Vec<String>) {
    if let Ok(rd) = fs::read_dir(dir) {
        for e in rd {
            let p = e.unwrap().path();
            if p.is_dir() {
                files_under(&p, base, out);
            } else {
                out.push(
                    p.strip_prefix(base)
                        .unwrap()
                        .to_string_lossy()
                        .replace('\\', "/"),
                );
            }
        }
    }
}

#[test]
fn fixture_projects_import_to_the_expected_project() {
    let update = std::env::var("UPDATE_GOLDEN").is_ok();
    let mut count = 0;
    for entry in fs::read_dir(fixtures()).unwrap() {
        let case = entry.unwrap().path();
        let name = case.file_name().unwrap().to_string_lossy().into_owned();
        let work = std::env::temp_dir().join(format!("kpdb-ef-fx-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&work);
        copy_input(&case, &work);
        let mut s = Session::open(&work).unwrap();
        let plan = plan_source(&s, "ef").unwrap();
        let codes: String = plan
            .diagnostics
            .iter()
            .map(|d| format!("{} {}\n", d.code, d.message))
            .collect();
        plan.apply(&mut s).unwrap();
        s.save().unwrap();

        let mut actual: Vec<(String, String)> = vec![("codes.txt".into(), codes)];
        actual.push((
            "kpdb.toml".into(),
            fs::read_to_string(work.join("kpdb.toml")).unwrap(),
        ));
        let mut sync = Vec::new();
        files_under(&work.join("sync"), &work, &mut sync);
        sync.sort();
        for f in sync {
            actual.push((f.clone(), fs::read_to_string(work.join(&f)).unwrap()));
        }

        let expected = case.join("expected");
        if update {
            let _ = fs::remove_dir_all(&expected);
            for (f, text) in &actual {
                let p = expected.join(f);
                fs::create_dir_all(p.parent().unwrap()).unwrap();
                fs::write(p, text).unwrap();
            }
        }
        let mut want = Vec::new();
        files_under(&expected, &expected, &mut want);
        want.sort();
        let mut have: Vec<String> = actual.iter().map(|(f, _)| f.clone()).collect();
        have.sort();
        assert_eq!(have, want, "files of fixture {name}");
        for (f, text) in &actual {
            let exp = fs::read_to_string(expected.join(f)).unwrap();
            assert_eq!(text, &exp, "fixture {name}: {f}");
        }
        count += 1;
    }
    assert!(count >= 2, "fixtures missing");
}

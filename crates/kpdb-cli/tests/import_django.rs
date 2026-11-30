//! `kpdb import` of a Django Source: static by default, `--run-sqlmigrate`
//! opt-in with a warning and explicit confirmation.
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

fn project() -> PathBuf {
    let n = N.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("kpdb-import-dj-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("web/shop/migrations")).unwrap();
    fs::write(
        dir.join("kpdb.toml"),
        "format_version = 1\n\n[sources.web]\nkind = \"django\"\ndialect = \"postgresql\"\npath = \"web\"\n",
    )
    .unwrap();
    fs::write(dir.join("web/manage.py"), "raise SystemExit('never')\n").unwrap();
    fs::write(dir.join("web/shop/migrations/0001_initial.py"), "").unwrap();
    fs::write(
        dir.join("web/shop/models.py"),
        "from django.db import models\n\n\nclass Item(models.Model):  # kpdb:thing\n    name = models.CharField(max_length=10)\n    tags = models.ManyToManyField(\"Item\")\n",
    )
    .unwrap();
    dir
}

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

#[test]
fn the_default_path_imports_statically_and_reports_what_it_skipped() {
    let dir = project();
    let (out, _, code) = run(&dir, &["import", "web", "--yes"], "");
    assert_eq!(code, 0, "{out}");
    assert!(
        out.contains("KP1351") && out.contains("ManyToManyField"),
        "{out}"
    );
    let m = fs::read_to_string(dir.join("kpdb.toml")).unwrap();
    assert!(m.contains("[tables.thing]"), "{m}");
    assert!(dir.join("sync/web.baseline.toml").is_file());
    // the project's own files are untouched
    assert_eq!(
        fs::read_to_string(dir.join("web/manage.py")).unwrap(),
        "raise SystemExit('never')\n"
    );
}

#[cfg(unix)]
mod sqlmigrate {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn fake_python(dir: &Path) -> String {
        let p = dir.join("fake-python.sh");
        fs::write(
            &p,
            format!(
                "#!/bin/sh\necho ran >> '{}'\necho 'CREATE TABLE shop_item (id serial PRIMARY KEY);'\n",
                dir.join("ran.log").display()
            ),
        )
        .unwrap();
        fs::set_permissions(&p, fs::Permissions::from_mode(0o755)).unwrap();
        p.to_string_lossy().into_owned()
    }

    #[test]
    fn declining_the_warning_runs_nothing() {
        let dir = project();
        let py = fake_python(&dir);
        let (out, err, code) = run(
            &dir,
            &["import", "web", "--run-sqlmigrate", "--python", &py],
            "n\n",
        );
        let all = format!("{out}{err}");
        assert_eq!(code, 1, "{all}");
        assert!(all.contains("runs project code"), "{all}");
        assert!(!dir.join("ran.log").exists());
        assert!(!dir.join("sync").exists());
    }

    #[test]
    fn json_without_the_confirm_flag_never_runs_project_code() {
        let dir = project();
        let py = fake_python(&dir);
        let (out, err, code) = run(
            &dir,
            &[
                "import",
                "web",
                "--run-sqlmigrate",
                "--python",
                &py,
                "--json",
            ],
            "y\n",
        );
        assert_eq!(code, 1, "{out}{err}");
        assert!(!dir.join("ran.log").exists());
    }

    #[test]
    fn answering_yes_runs_sqlmigrate_and_imports_its_sql() {
        let dir = project();
        let py = fake_python(&dir);
        // first answer confirms running project code, second applies the Plan
        let (out, err, code) = run(
            &dir,
            &["import", "web", "--run-sqlmigrate", "--python", &py],
            "y\ny\n",
        );
        assert_eq!(code, 0, "{out}{err}");
        assert!(fs::read_to_string(dir.join("ran.log"))
            .unwrap()
            .contains("ran"));
        let m = fs::read_to_string(dir.join("kpdb.toml")).unwrap();
        assert!(m.contains("[tables.shop_item]"), "{m}");
    }

    #[test]
    fn the_confirm_flag_skips_the_question() {
        let dir = project();
        let py = fake_python(&dir);
        let (out, err, code) = run(
            &dir,
            &[
                "import",
                "web",
                "--run-sqlmigrate",
                "--python",
                &py,
                "--confirm-run-code",
                "--yes",
            ],
            "",
        );
        assert_eq!(code, 0, "{out}{err}");
        assert!(err.contains("runs project code") || out.contains("runs project code"));
    }
}

#[test]
fn field_markers_give_the_field_ids_on_import() {
    let dir = project();
    fs::write(
        dir.join("web/shop/models.py"),
        "from django.db import models\n\n\nclass Item(models.Model):  # kpdb:thing\n    name = models.CharField(max_length=10, db_column=\"label\")  # kpdb:thing.title\n",
    )
    .unwrap();
    let (out, _, code) = run(&dir, &["import", "web", "--yes"], "");
    assert_eq!(code, 0, "{out}");
    let m = fs::read_to_string(dir.join("kpdb.toml")).unwrap();
    assert!(m.contains("[tables.thing.fields.title]"), "{m}");
    assert!(!m.contains("fields.label"), "{m}");
}

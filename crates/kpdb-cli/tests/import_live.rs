//! `kpdb import` of a live-database Source (SQLite files; PostgreSQL is
//! covered by the kpdb-introspect tests, which need a server).
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

const MANIFEST: &str = "format_version = 1\nname = \"App\"\n\n[sources.app]\nkind = \"database\"\ndialect = \"sqlite\"\nconnection = \"app\"\n";

fn project(manifest: &str, db_sql: &str) -> PathBuf {
    let n = N.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("kpdb-live-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("kpdb.toml"), manifest).unwrap();
    rusqlite::Connection::open(dir.join("app.db"))
        .unwrap()
        .execute_batch(db_sql)
        .unwrap();
    dir
}

fn kpdb(dir: &Path, args: &[&str], env: &[(&str, &str)]) -> (String, String, i32) {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_kpdb"));
    cmd.args(args).current_dir(dir).stdin(Stdio::null());
    for (k, v) in env {
        cmd.env(k, v);
    }
    let out = cmd.output().unwrap();
    (
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
        out.status.code().unwrap(),
    )
}

const SQL: &str = "CREATE TABLE account (id INTEGER PRIMARY KEY, email TEXT NOT NULL);
CREATE TABLE audit_log (id INTEGER PRIMARY KEY, what TEXT);";

#[test]
fn a_connection_url_from_the_environment_imports_and_the_manifest_stays_secret_free() {
    let dir = project(MANIFEST, SQL);
    let url = dir.join("app.db");
    let (out, err, code) = kpdb(
        &dir,
        &["import", "app", "--yes"],
        &[("KPDB_URL_APP", url.to_str().unwrap())],
    );
    assert_eq!(code, 0, "{out}\n{err}");
    assert!(out.contains("Imported source `app`"), "{out}");
    let toml = fs::read_to_string(dir.join("kpdb.toml")).unwrap();
    assert!(toml.contains("[tables.account]") && toml.contains("[tables.audit_log]"));
    assert!(
        !toml.contains(url.to_str().unwrap()),
        "the location is not stored"
    );
    assert!(dir.join("sync/app.baseline.toml").exists());
}

#[test]
fn the_url_flag_and_the_sources_filters_apply() {
    let manifest = format!("{MANIFEST}exclude = [\"audit_*\"]\n");
    let dir = project(&manifest, SQL);
    let url = dir.join("app.db");
    let (out, err, code) = kpdb(
        &dir,
        &["import", "app", "--yes", "--url", url.to_str().unwrap()],
        &[],
    );
    assert_eq!(code, 0, "{out}\n{err}");
    let toml = fs::read_to_string(dir.join("kpdb.toml")).unwrap();
    assert!(toml.contains("[tables.account]") && !toml.contains("audit_log"));
}

#[test]
fn without_a_connection_the_error_says_what_to_set_and_nothing_is_written() {
    let dir = project(MANIFEST, SQL);
    let before = fs::read_to_string(dir.join("kpdb.toml")).unwrap();
    let (out, _err, code) = kpdb(&dir, &["import", "app", "--yes"], &[]);
    assert_eq!(code, 1, "{out}");
    assert!(
        out.contains("KP1255") && out.contains("KPDB_URL_APP"),
        "{out}"
    );
    assert_eq!(fs::read_to_string(dir.join("kpdb.toml")).unwrap(), before);
}

/// 5,000 tables, one read in batches; Ctrl-C part way leaves the Project
/// exactly as it was.
#[cfg(unix)]
#[test]
fn ctrl_c_during_a_large_import_leaves_the_project_untouched() {
    let mut sql = String::from("BEGIN;\n");
    for i in 0..5000 {
        sql.push_str(&format!(
            "CREATE TABLE t{i:04} (id INTEGER PRIMARY KEY, a TEXT, b TEXT, c TEXT);\n"
        ));
    }
    sql.push_str("COMMIT;\n");
    let dir = project(MANIFEST, &sql);
    let before = fs::read(dir.join("kpdb.toml")).unwrap();
    let url = dir.join("app.db");

    let mut child = Command::new(env!("CARGO_BIN_EXE_kpdb"))
        .args(["import", "app", "--yes", "--batch-size", "10"])
        .env("KPDB_URL_APP", url.to_str().unwrap())
        .current_dir(&dir)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stderr = BufReader::new(child.stderr.take().unwrap());
    let mut seen = Vec::new();
    let mut line = String::new();
    // wait for the first batch to be reported, then interrupt
    loop {
        line.clear();
        assert!(
            stderr.read_line(&mut line).unwrap() > 0,
            "ended early: {seen:?}"
        );
        seen.push(line.trim().to_string());
        if line.starts_with("read ") {
            break;
        }
    }
    Command::new("kill")
        .args(["-INT", &child.id().to_string()])
        .status()
        .unwrap();
    let out = child.wait_with_output().unwrap();
    let rest = String::from_utf8_lossy(&out.stdout).into_owned();
    assert_eq!(out.status.code(), Some(1), "{rest}");
    assert!(rest.contains("KP1252"), "{rest}");
    assert_eq!(fs::read(dir.join("kpdb.toml")).unwrap(), before);
    assert!(!dir.join("sync").exists());
}

#[test]
fn reimporting_an_unchanged_live_source_plans_nothing() {
    let dir = project(MANIFEST, SQL);
    let url = dir.join("app.db");
    let env = [("KPDB_URL_APP", url.to_str().unwrap())];
    let (out, err, code) = kpdb(&dir, &["import", "app", "--yes"], &env);
    assert_eq!(code, 0, "{out}\n{err}");
    let before = fs::read_to_string(dir.join("kpdb.toml")).unwrap();

    let (out, err, code) = kpdb(&dir, &["import", "app", "--json"], &env);
    assert_eq!(code, 0, "{out}\n{err}");
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v["changes"].as_array().unwrap().len(), 0, "{out}");
    assert_eq!(v["conflicts"].as_array().unwrap().len(), 0, "{out}");
    // the decision flags are accepted on a live Source too
    let (out, err, code) = kpdb(
        &dir,
        &[
            "import",
            "app",
            "--take-source",
            "--accept-renames",
            "--yes",
        ],
        &env,
    );
    assert_eq!(code, 0, "{out}\n{err}");
    assert_eq!(fs::read_to_string(dir.join("kpdb.toml")).unwrap(), before);
}

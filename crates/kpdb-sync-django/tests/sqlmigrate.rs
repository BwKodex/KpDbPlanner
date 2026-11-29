//! The opt-in `sqlmigrate` path. The interpreter is a stand-in shell script,
//! so no Python or Django is needed; it records how it was called.
#![cfg(unix)]
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use kpdb_core::command::Session;
use kpdb_sync_django::{plan_source, Options, SqlMigrate};

static N: AtomicU32 = AtomicU32::new(0);

struct Env {
    dir: PathBuf,
    python: String,
    log: PathBuf,
}

fn env(script_body: &str) -> Env {
    let dir = std::env::temp_dir().join(format!(
        "kpdb-sqlmig-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::SeqCst)
    ));
    let web = dir.join("web");
    fs::create_dir_all(web.join("shop/migrations")).unwrap();
    fs::write(web.join("manage.py"), "# never run directly\n").unwrap();
    fs::write(web.join("shop/migrations/0001_initial.py"), "").unwrap();
    fs::write(web.join("shop/migrations/0002_more.py"), "").unwrap();
    fs::write(web.join("shop/migrations/__init__.py"), "").unwrap();
    fs::write(
        dir.join("kpdb.toml"),
        "format_version = 1\n\n[sources.web]\nkind = \"django\"\ndialect = \"postgresql\"\npath = \"web\"\n",
    )
    .unwrap();
    let log = dir.join("calls.log");
    let python = dir.join("fake-python.sh");
    fs::write(
        &python,
        format!(
            "#!/bin/sh\necho \"$(pwd | xargs basename) $@\" >> '{}'\n{script_body}\n",
            log.display()
        ),
    )
    .unwrap();
    fs::set_permissions(&python, fs::Permissions::from_mode(0o755)).unwrap();
    Env {
        dir,
        python: python.to_string_lossy().into_owned(),
        log,
    }
}

fn opts(e: &Env, confirmed: bool) -> Options {
    Options {
        sqlmigrate: Some(SqlMigrate {
            python: e.python.clone(),
            confirmed,
        }),
    }
}

const OK_SCRIPT: &str = r#"
case "$4" in
  0001_initial) echo "BEGIN;"; echo "CREATE TABLE shop_item (id serial PRIMARY KEY, name varchar(10) NOT NULL);"; echo "COMMIT;";;
  0002_more) echo "CREATE TABLE shop_tag (id serial PRIMARY KEY);";;
esac
"#;

#[test]
fn without_confirmation_nothing_is_run() {
    let e = env(OK_SCRIPT);
    let s = Session::open(&e.dir).unwrap();
    let err = plan_source(&s, "web", &opts(&e, false)).unwrap_err();
    assert!(
        err.iter().any(|d| d.code == "KP1354" && d.is_error()),
        "{err:?}"
    );
    assert!(err[0].message.contains("runs project code"), "{err:?}");
    assert!(
        !e.log.exists(),
        "the interpreter must not have been started"
    );
}

#[test]
fn confirmed_runs_sqlmigrate_per_migration_in_order_and_imports_the_sql() {
    let e = env(OK_SCRIPT);
    let s = Session::open(&e.dir).unwrap();
    let plan = plan_source(&s, "web", &opts(&e, true)).unwrap();
    assert!(!plan.has_errors(), "{:?}", plan.diagnostics);
    let log = fs::read_to_string(&e.log).unwrap();
    assert_eq!(
        log.lines().collect::<Vec<_>>(),
        [
            "web manage.py sqlmigrate shop 0001_initial",
            "web manage.py sqlmigrate shop 0002_more"
        ]
    );
    let ids: Vec<String> = plan
        .changes
        .iter()
        .filter_map(|c| match c {
            kpdb_core::plan::Change::AddObject(o) => Some(o.id.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(ids, ["shop_item", "shop_tag"]);
}

#[test]
fn a_failing_sqlmigrate_is_an_error_with_its_message() {
    let e = env("echo 'ModuleNotFoundError: no django' >&2; exit 1");
    let s = Session::open(&e.dir).unwrap();
    let err = plan_source(&s, "web", &opts(&e, true)).unwrap_err();
    assert!(err[0].message.contains("ModuleNotFoundError"), "{err:?}");
    assert_eq!(err[0].code, "KP1354");
}

#[test]
fn a_missing_manage_py_is_an_error_and_nothing_is_run() {
    let e = env(OK_SCRIPT);
    fs::remove_file(Path::new(&e.dir).join("web/manage.py")).unwrap();
    let s = Session::open(&e.dir).unwrap();
    let err = plan_source(&s, "web", &opts(&e, true)).unwrap_err();
    assert!(err[0].message.contains("manage.py"), "{err:?}");
    assert!(!e.log.exists());
}

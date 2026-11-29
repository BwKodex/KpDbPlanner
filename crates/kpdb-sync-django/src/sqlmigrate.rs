//! The opt-in path: run the project's own `manage.py sqlmigrate`. This
//! executes project code; nothing here runs unless the caller passes a
//! confirmed [`SqlMigrate`].

use std::fs;
use std::path::Path;
use std::process::Command;

use kpdb_core::import::SqlFile;
use kpdb_core::Diagnostic;

use crate::codes::SQLMIGRATE_FAILED;
use crate::plan::{error, SqlMigrate};

/// The warning shown before the opt-in path runs anything.
pub const WARNING: &str = "this runs project code: `manage.py sqlmigrate` imports your Django settings, apps and migrations, and may connect to your database";

/// `(app, migration)` pairs found on disk, in app then migration order.
fn migrations(root: &Path) -> std::io::Result<Vec<(String, String)>> {
    let mut apps: Vec<_> = fs::read_dir(root)?
        .filter_map(Result::ok)
        .filter(|e| e.path().join("migrations").is_dir())
        .collect();
    apps.sort_by_key(|e| e.file_name());
    let mut out = Vec::new();
    for app in apps {
        let mut names: Vec<String> = fs::read_dir(app.path().join("migrations"))?
            .filter_map(Result::ok)
            .filter_map(|e| {
                let n = e.file_name().to_string_lossy().into_owned();
                let stem = n.strip_suffix(".py")?;
                stem.chars().next().filter(char::is_ascii_digit)?;
                Some(stem.to_string())
            })
            .collect();
        names.sort();
        let label = app.file_name().to_string_lossy().into_owned();
        out.extend(names.into_iter().map(|n| (label.clone(), n)));
    }
    Ok(out)
}

/// Run `sqlmigrate` for every migration under `root` (the folder with
/// `manage.py`) and return the SQL, one file per migration.
pub fn run(root: &Path, opts: &SqlMigrate) -> Result<Vec<SqlFile>, Vec<Diagnostic>> {
    let fail = |m: String| error(SQLMIGRATE_FAILED, m);
    if !opts.confirmed {
        return Err(fail(format!(
            "{WARNING}; it was not confirmed, so nothing was run"
        )));
    }
    if !root.join("manage.py").is_file() {
        return Err(fail(format!(
            "no manage.py in `{}`; nothing was run",
            root.display()
        )));
    }
    let list = migrations(root).map_err(|e| fail(format!("cannot list migrations: {e}")))?;
    if list.is_empty() {
        return Err(fail("no migrations found; nothing to import".into()));
    }
    let mut files = Vec::new();
    for (app, migration) in list {
        let out = Command::new(&opts.python)
            .args(["manage.py", "sqlmigrate", &app, &migration])
            .current_dir(root)
            .output()
            .map_err(|e| fail(format!("cannot run `{}`: {e}", opts.python)))?;
        if !out.status.success() {
            return Err(fail(format!(
                "`sqlmigrate {app} {migration}` failed: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            )));
        }
        files.push(SqlFile {
            path: format!("{app}/migrations/{migration}.py (sqlmigrate)"),
            text: String::from_utf8_lossy(&out.stdout).into_owned(),
        });
    }
    Ok(files)
}

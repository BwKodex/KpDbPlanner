//! From a Source named in the manifest to a Plan: find the Source, pick the
//! dialect reader, read its files, plan against the current Project.
//!
//! The reader registry ([`reader_for`]) is the seam new dialects plug into.

use std::fs;
use std::path::{Path, PathBuf};

use super::{codes, ReadResult, SqlFile};
use crate::baseline::{self, Baseline};
use crate::command::Session;
use crate::diagnostic::{Diagnostic, Severity};
use crate::model::SourceConfig;
use crate::plan::{Decisions, Plan};

/// A dialect's DDL reader.
pub type DdlReader = fn(&[SqlFile]) -> ReadResult;

/// The DDL reader of a Dialect, if there is one yet.
pub fn reader_for(dialect: &str) -> Option<DdlReader> {
    match dialect {
        super::postgres::DIALECT => Some(super::postgres::read),
        super::mssql::DIALECT => Some(super::mssql::read),
        // MariaDB is read with the MySQL reader.
        super::mysql::DIALECT | super::mysql::MARIADB => Some(super::mysql::read),
        super::sqlite::DIALECT => Some(super::sqlite::read),
        _ => None,
    }
}

fn bad(message: String) -> Vec<Diagnostic> {
    vec![Diagnostic {
        severity: Severity::Error,
        code: codes::BAD_SOURCE,
        message,
        file: None,
        line: None,
        id_path: None,
    }]
}

/// Every `.sql` file at `path` (a file, or a folder searched recursively),
/// in path order.
fn sql_files(path: &Path) -> std::io::Result<Vec<PathBuf>> {
    if path.is_file() {
        return Ok(vec![path.to_path_buf()]);
    }
    fn walk(dir: &Path, out: &mut Vec<PathBuf>) -> std::io::Result<()> {
        for e in fs::read_dir(dir)? {
            let p = e?.path();
            if p.is_dir() {
                walk(&p, out)?;
            } else if p.extension().is_some_and(|x| x.eq_ignore_ascii_case("sql")) {
                out.push(p);
            }
        }
        Ok(())
    }
    let mut out = Vec::new();
    walk(path, &mut out)?;
    out.sort();
    Ok(out)
}

/// Plan the import of Source `name` into the Session's Project. Reads the
/// Source's files; writes nothing. `Err` holds Diagnostics when the Source
/// cannot be used at all; per-statement problems are in the Plan's report.
pub fn plan_source(session: &Session, name: &str) -> Result<Plan, Vec<Diagnostic>> {
    plan_source_with(session, name, &Decisions::default())
}

/// [`plan_source`] with the user's answers to an earlier round: accepted
/// renames and conflict resolutions.
pub fn plan_source_with(
    session: &Session,
    name: &str,
    decisions: &Decisions,
) -> Result<Plan, Vec<Diagnostic>> {
    let project = session.project();
    let Some(cfg) = project.manifest.sources.get(name) else {
        let known: Vec<&str> = project
            .manifest
            .sources
            .keys()
            .map(String::as_str)
            .collect();
        return Err(bad(format!(
            "no source named `{name}` in the manifest (known: {})",
            if known.is_empty() {
                "none".to_string()
            } else {
                known.join(", ")
            }
        )));
    };
    if name.is_empty()
        || !name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-')
    {
        return Err(bad(format!(
            "source name `{name}` must use lowercase letters, digits, `_` and `-` (it names the Baseline file)"
        )));
    }
    if cfg.kind != "ddl" {
        return Err(bad(format!(
            "source `{name}` has kind `{}`; only kind `ddl` can be imported so far",
            cfg.kind
        )));
    }
    let Some(read) = reader_for(&cfg.dialect) else {
        return Err(bad(format!(
            "source `{name}`: no DDL reader for dialect `{}` yet (available: {})",
            cfg.dialect, "postgresql, mssql, mysql, mariadb, sqlite"
        )));
    };
    let Some(rel) = &cfg.path else {
        return Err(bad(format!("source `{name}` has no `path`")));
    };
    let root = session.dir().join(rel);
    let paths =
        sql_files(&root).map_err(|e| bad(format!("source `{name}`: cannot read `{rel}`: {e}")))?;
    let mut files = Vec::new();
    for p in paths {
        let text = fs::read_to_string(&p).map_err(|e| {
            bad(format!(
                "source `{name}`: cannot read `{}`: {e}",
                p.display()
            ))
        })?;
        let shown = p
            .strip_prefix(session.dir())
            .unwrap_or(&p)
            .to_string_lossy()
            .replace('\\', "/");
        files.push(SqlFile { path: shown, text });
    }
    Ok(plan_read(session, name, cfg, read(&files), decisions))
}

/// Plan what was read from Source `name` against the Session's Project: read
/// the Source's Baseline and run the three-way merge with `decisions`. Shared
/// by file and live Sources so both get the same re-import behaviour.
pub(super) fn plan_read(
    session: &Session,
    name: &str,
    cfg: &SourceConfig,
    read: ReadResult,
    decisions: &Decisions,
) -> Plan {
    let project = session.project();
    let mut extra = Vec::new();
    let existing = match session.file_text(&baseline::path_for(name)) {
        Some(t) => match Baseline::parse(t) {
            Ok(b) => Some(b),
            Err(e) => {
                extra.push(Diagnostic {
                    severity: Severity::Warning,
                    code: codes::BAD_BASELINE,
                    message: format!("Baseline of source `{name}` is unreadable ({e}); ignored"),
                    file: Some(baseline::path_for(name)),
                    line: None,
                    id_path: None,
                });
                None
            }
        },
        None => None,
    };
    let mut plan =
        crate::plan::import::plan_with(project, name, cfg, read, existing.as_ref(), decisions);
    extra.append(&mut plan.diagnostics);
    plan.diagnostics = extra;
    plan
}

//! From a Django Source named in the manifest to a Plan: read the models
//! (statically, or through the opt-in `sqlmigrate` path), then hand the
//! result to the shared Plan engine.

use kpdb_core::baseline::{self, Baseline};
use kpdb_core::command::Session;
use kpdb_core::import::ReadResult;
use kpdb_core::plan::import::passes_filters;
use kpdb_core::plan::{Decisions, Plan};
use kpdb_core::{Diagnostic, Severity};

use crate::{codes, collect_py_files, read, sqlmigrate, DjangoRead};

/// How to import.
#[derive(Debug, Clone, Default)]
pub struct Options {
    /// The opt-in path: run `manage.py sqlmigrate` and import its SQL. It
    /// runs the project's code, so it needs [`SqlMigrate::confirmed`].
    pub sqlmigrate: Option<SqlMigrate>,
}

#[derive(Debug, Clone)]
pub struct SqlMigrate {
    /// The Python interpreter to run `manage.py` with.
    pub python: String,
    /// The user has explicitly accepted that project code runs. Without it
    /// nothing is run.
    pub confirmed: bool,
}

pub(crate) fn error(code: &'static str, message: String) -> Vec<Diagnostic> {
    vec![Diagnostic {
        severity: Severity::Error,
        code,
        message,
        file: None,
        line: None,
        id_path: None,
    }]
}

/// Plan the import of Django Source `name` into the Session's Project.
/// Reads files (and, only with [`Options::sqlmigrate`], runs the project's
/// `manage.py`); writes nothing. `Err` holds Diagnostics when the Source
/// cannot be used at all.
pub fn plan_source(
    session: &Session,
    name: &str,
    options: &Options,
) -> Result<Plan, Vec<Diagnostic>> {
    plan_source_with(session, name, options, &Decisions::default())
}

/// [`plan_source`] with the user's answers to an earlier round (accepted
/// renames, conflict resolutions), as for any re-import.
pub fn plan_source_with(
    session: &Session,
    name: &str,
    options: &Options,
    decisions: &Decisions,
) -> Result<Plan, Vec<Diagnostic>> {
    let project = session.project();
    let bad = |m: String| error(codes::BAD_SOURCE, m);
    let Some(cfg) = project.manifest.sources.get(name) else {
        return Err(bad(format!("no source named `{name}` in the manifest")));
    };
    if cfg.kind != "django" {
        return Err(bad(format!(
            "source `{name}` has kind `{}`, not `django`",
            cfg.kind
        )));
    }
    let Some(rel) = &cfg.path else {
        return Err(bad(format!(
            "source `{name}` has no `path` (the Django project folder)"
        )));
    };
    let root = session.dir().join(rel);

    let (read_result, marker_ids, field_markers) = match &options.sqlmigrate {
        None => {
            let files = collect_py_files(&root)
                .map_err(|e| bad(format!("source `{name}`: cannot read `{rel}`: {e}")))?;
            let shown: Vec<_> = files
                .into_iter()
                .map(|mut f| {
                    f.path = format!("{}/{}", rel.trim_end_matches('/'), f.path);
                    f
                })
                .collect();
            let DjangoRead {
                model,
                mut diagnostics,
                marker_ids,
                field_markers,
                ..
            } = read(&shown);
            if model.objects.is_empty() && !diagnostics.iter().any(Diagnostic::is_error) {
                diagnostics.push(Diagnostic {
                    severity: Severity::Warning,
                    code: codes::NO_MODELS,
                    message: format!("no Django models found under `{rel}`"),
                    file: None,
                    line: None,
                    id_path: None,
                });
            }
            (ReadResult { model, diagnostics }, marker_ids, field_markers)
        }
        Some(sm) => {
            let sql = sqlmigrate::run(&root, sm)?;
            let Some(reader) = kpdb_core::import::reader_for(&cfg.dialect) else {
                return Err(bad(format!(
                    "source `{name}`: no DDL reader for dialect `{}` yet",
                    cfg.dialect
                )));
            };
            (reader(&sql), Default::default(), Default::default())
        }
    };

    let mut extra = Vec::new();
    let existing = match session.file_text(&baseline::path_for(name)) {
        Some(t) => match Baseline::parse(t) {
            Ok(b) => Some(b),
            Err(e) => {
                extra.push(Diagnostic {
                    severity: Severity::Warning,
                    code: kpdb_core::import::codes::BAD_BASELINE,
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

    // `kpdb:<id>` markers name Ids: new Objects take them as their Id.
    let mut decisions = decisions.clone();
    for (qn, id) in &marker_ids {
        if read_result.model.find(qn).is_some() && passes_filters(cfg, qn) {
            decisions.id_hints.insert(qn.clone(), id.clone());
        }
    }
    for (qn, fields) in field_markers {
        if read_result.model.find(&qn).is_some() {
            decisions.field_id_hints.insert(qn, fields);
        }
    }
    let mut plan = kpdb_core::plan::import::plan_with(
        project,
        name,
        cfg,
        read_result,
        existing.as_ref(),
        &decisions,
    );
    extra.append(&mut plan.diagnostics);
    plan.diagnostics = extra;
    Ok(plan)
}

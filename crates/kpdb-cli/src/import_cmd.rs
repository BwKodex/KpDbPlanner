//! `kpdb import <source>`: read a Source into a Plan, show it, and apply it
//! on confirmation (`--yes`, or answering `y`). `--check` shows the Plan and
//! writes nothing.
//!
//! Exit codes: 0 when the Plan was shown (and applied, if confirmed) with no
//! error Diagnostics; 1 when the report holds errors (a statement that
//! failed to parse still lets the rest import), the Source cannot be used,
//! the Plan was rejected, or the user declined.

use std::io::{BufRead, Write};
use std::process::ExitCode;

use kpdb_core::command::{SaveError, Session};
use kpdb_core::plan::{Change, Plan};
use kpdb_core::Diagnostic;
use serde::Serialize;

use crate::{exit, print_diagnostics, print_json, Common, EXIT_ERRORS, EXIT_OK};

#[derive(clap::Args)]
pub struct ImportArgs {
    /// Name of the Source in the manifest (`[sources.<name>]`).
    pub source: String,
    /// Show the Plan and write nothing.
    #[arg(long)]
    pub check: bool,
    /// Apply the Plan without asking. With `--json`, nothing is asked: the
    /// Plan is applied only with `--yes`.
    #[arg(long, short = 'y')]
    pub yes: bool,
    /// A live-database Source: the database location (URL, or a SQLite
    /// file). Otherwise it is looked up in `KPDB_URL_<NAME>`, `KPDB_URL` or
    /// the `PG*` variables; it is never stored in the manifest.
    #[arg(long)]
    pub url: Option<String>,
    /// A live-database Source: tables read per round (default 500).
    #[arg(long, hide = true)]
    pub batch_size: Option<usize>,
    /// Django Sources only: run `manage.py sqlmigrate` and import its SQL
    /// instead of reading the models statically. This RUNS PROJECT CODE and
    /// asks for confirmation first.
    #[arg(long)]
    pub run_sqlmigrate: bool,
    /// With `--run-sqlmigrate`: the Python interpreter to use.
    #[arg(long, default_value = "python3", requires = "run_sqlmigrate")]
    pub python: String,
    /// With `--run-sqlmigrate`: confirm running project code without
    /// asking (required with `--json`, which never asks).
    #[arg(long, requires = "run_sqlmigrate")]
    pub confirm_run_code: bool,
    #[command(flatten)]
    pub common: Common,
}

/// The Plan of Source `args.source`: a Django Source goes through the
/// Django importer, anything else through the DDL importer.
fn make_plan(session: &Session, args: &ImportArgs) -> Result<Plan, Vec<Diagnostic>> {
    // a live database goes through the introspection readers
    if let Some(planned) = crate::live::plan(session, args) {
        return planned;
    }
    let kind = session
        .project()
        .manifest
        .sources
        .get(&args.source)
        .map(|s| s.kind.as_str());
    if kind != Some("django") {
        if args.run_sqlmigrate {
            return Err(vec![Diagnostic {
                severity: kpdb_core::Severity::Error,
                code: "KP1356",
                message: format!(
                    "`--run-sqlmigrate` applies to Django Sources; `{}` is not one",
                    args.source
                ),
                file: None,
                line: None,
                id_path: None,
            }]);
        }
        return kpdb_core::import::plan_source(session, &args.source);
    }
    let mut options = kpdb_sync_django::Options::default();
    if args.run_sqlmigrate {
        eprintln!("warning: {}", kpdb_sync_django::SQLMIGRATE_WARNING);
        let confirmed = args.confirm_run_code
            || (!args.common.json && confirm("Run project code (sqlmigrate)?"));
        options.sqlmigrate = Some(kpdb_sync_django::SqlMigrate {
            python: args.python.clone(),
            confirmed,
        });
    }
    kpdb_sync_django::plan_source(session, &args.source, &options)
}

#[derive(Serialize)]
struct Output<'a> {
    ok: bool,
    source: &'a str,
    dialect: &'a str,
    /// Whether the Plan was written to disk.
    applied: bool,
    changes: &'a [Change],
    diagnostics: &'a [Diagnostic],
    /// Files written (empty unless applied).
    written: &'a [String],
}

fn confirm(question: &str) -> bool {
    print!("{question} [y/N] ");
    let _ = std::io::stdout().flush();
    let mut line = String::new();
    if std::io::stdin().lock().read_line(&mut line).is_err() {
        return false;
    }
    matches!(line.trim().to_lowercase().as_str(), "y" | "yes")
}

fn show(plan: &Plan, applied: bool, written: &[String], extra: &[Diagnostic], json: bool) {
    let mut diagnostics = plan.diagnostics.clone();
    diagnostics.extend(extra.iter().cloned());
    if json {
        print_json(Output {
            ok: !diagnostics.iter().any(Diagnostic::is_error),
            source: &plan.source,
            dialect: &plan.dialect,
            applied,
            changes: &plan.changes,
            diagnostics: &diagnostics,
            written,
        });
        return;
    }
    if applied {
        println!(
            "Imported source `{}`: {} changes",
            plan.source,
            plan.changes.len()
        );
        for f in written {
            println!("  wrote {f}");
        }
    }
    for d in &diagnostics {
        print!("{}", d.render());
    }
}

pub fn run(args: ImportArgs) -> ExitCode {
    let json = args.common.json;
    let mut session = match Session::open(&args.common.project) {
        Ok(s) => s,
        Err(diags) => {
            print_diagnostics(&diags, json, false);
            return exit(EXIT_ERRORS);
        }
    };
    if session.diagnostics().iter().any(Diagnostic::is_error) {
        print_diagnostics(session.diagnostics(), json, false);
        return exit(EXIT_ERRORS);
    }
    let plan = match make_plan(&session, &args) {
        Ok(p) => p,
        Err(diags) => {
            print_diagnostics(&diags, json, false);
            return exit(EXIT_ERRORS);
        }
    };
    let failed = plan.has_errors();
    if !json {
        print!("{}", plan.render());
    }
    if plan.is_empty() {
        if !json {
            println!("Nothing to import.");
        }
        show(&plan, false, &[], &[], json);
        return exit(if failed { EXIT_ERRORS } else { EXIT_OK });
    }
    let go = if args.check {
        false
    } else if args.yes {
        true
    } else if json {
        false
    } else {
        // the report first, so the question is asked with everything in view
        for d in &plan.diagnostics {
            print!("{}", d.render());
        }
        let ok = confirm(&format!("Apply {} changes?", plan.changes.len()));
        if !ok {
            println!("Not applied.");
            return exit(EXIT_ERRORS);
        }
        true
    };
    if !go {
        show(&plan, false, &[], &[], json);
        return exit(if failed { EXIT_ERRORS } else { EXIT_OK });
    }
    let applied = match plan.apply(&mut session) {
        Ok(a) => a,
        Err(rejected) => {
            print_diagnostics(&rejected.diagnostics, json, false);
            return exit(EXIT_ERRORS);
        }
    };
    let written = match session.save() {
        Ok(w) => w,
        Err(SaveError::ChangedOnDisk(files)) => {
            eprintln!(
                "error: files changed on disk meanwhile, nothing written: {}",
                files.join(", ")
            );
            return exit(EXIT_ERRORS);
        }
        Err(SaveError::Io(d)) => {
            print_diagnostics(&[d], json, false);
            return exit(EXIT_ERRORS);
        }
    };
    show(&plan, true, &written, &applied.warnings, json);
    exit(if failed { EXIT_ERRORS } else { EXIT_OK })
}

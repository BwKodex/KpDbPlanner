//! `kpdb import <source>`: read a Source into a Plan, show it, and apply it
//! on confirmation (`--yes`, or answering `y`). `--check` shows the Plan and
//! writes nothing.
//!
//! Re-importing a Source merges it with the Project (a three-way merge
//! against the Source's Baseline). What the Source changed is applied;
//! what only the Project holds is never touched. Two things need a decision:
//!
//! * renames: a removed Object plus a new one that look alike are listed as
//!   a suggestion. `--accept-rename ID=NAME` (repeatable, NAME is
//!   `schema.name` or `name`) or `--accept-renames` (all suggestions) keep
//!   the Id, comments and Layout entries;
//! * conflicts: the same attribute changed on both sides.
//!   `--resolve KEY=source|project` (repeatable; KEY as shown in the Plan),
//!   or `--take-source` / `--keep-project` for all that are left.
//!
//! Interactively (no `--yes`, `--check` or `--json`) each suggestion and
//! conflict is asked about. Unresolved conflicts are reported, the rest of
//! the Plan still applies, and the exit code is 1.
//!
//! Exit codes: 0 when the Plan was shown (and applied, if confirmed) with no
//! error Diagnostics; 1 when the report holds errors (a statement that
//! failed to parse still lets the rest import), the Source cannot be used,
//! the Plan was rejected, or the user declined.

use std::io::{BufRead, Write};
use std::process::ExitCode;

use kpdb_core::command::{SaveError, Session};
use kpdb_core::import::model::QualName;
use kpdb_core::merge::{Conflict, Resolution};
use kpdb_core::plan::{Change, Decisions, Plan, RenameSuggestion};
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
    /// Accept a suggested rename: `ID=NAME`, NAME being `schema.name` or
    /// `name` as in the Source. Repeatable.
    #[arg(long = "accept-rename", value_name = "ID=NAME")]
    pub accept_rename: Vec<String>,
    /// Accept every suggested rename.
    #[arg(long)]
    pub accept_renames: bool,
    /// Settle a conflict: `KEY=source` or `KEY=project`. Repeatable.
    #[arg(long = "resolve", value_name = "KEY=source|project")]
    pub resolve: Vec<String>,
    /// Settle every conflict not named by `--resolve` with the Source's value.
    #[arg(long, conflicts_with = "keep_project")]
    pub take_source: bool,
    /// Settle every conflict not named by `--resolve` with the Project's value.
    #[arg(long)]
    pub keep_project: bool,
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
    /// EF sources only: import the SQL script of `dotnet ef migrations
    /// script` instead of reading the C# code. This builds and RUNS the
    /// project; a warning is shown and confirmation is required.
    #[arg(long)]
    pub run_ef_tools: bool,
    /// Confirm running the project's code for `--run-ef-tools` without a
    /// prompt (`--yes` does not).
    #[arg(long, requires = "run_ef_tools")]
    pub confirm_run_project_code: bool,
    #[command(flatten)]
    pub common: Common,
}

/// The Plan of Source `args.source`: a Django Source goes through the
/// Django importer, anything else through the DDL importer.
fn make_plan(
    session: &Session,
    args: &ImportArgs,
    decisions: &Decisions,
) -> Result<Plan, Vec<Diagnostic>> {
    // a live database goes through the introspection readers
    if let Some(planned) = crate::live::plan(session, args, decisions) {
        return planned;
    }
    let kind = session
        .project()
        .manifest
        .sources
        .get(&args.source)
        .map(|s| s.kind.as_str());
    if kind == Some(kpdb_ef::KIND) || args.run_ef_tools {
        return crate::ef_import::plan(session, args, decisions);
    }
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
        return kpdb_core::import::plan_source_with(session, &args.source, decisions);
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
    kpdb_sync_django::plan_source_with(session, &args.source, &options, decisions)
}

#[derive(Serialize)]
struct Output<'a> {
    ok: bool,
    source: &'a str,
    dialect: &'a str,
    /// Whether the Plan was written to disk.
    applied: bool,
    changes: &'a [Change],
    conflicts: &'a [Conflict],
    renames: &'a [RenameSuggestion],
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

fn parse_name(text: &str) -> QualName {
    match text.split_once('.') {
        Some((s, n)) => QualName::new(Some(s), n),
        None => QualName::new(None, text),
    }
}

/// The decisions given as flags.
fn decisions_from(args: &ImportArgs) -> Result<Decisions, String> {
    let mut d = Decisions::default();
    for a in &args.accept_rename {
        let (id, name) = a
            .split_once('=')
            .ok_or_else(|| format!("--accept-rename wants ID=NAME, got `{a}`"))?;
        d.renames.insert(id.to_string(), parse_name(name));
    }
    for r in &args.resolve {
        let (key, how) = r
            .split_once('=')
            .ok_or_else(|| format!("--resolve wants KEY=source|project, got `{r}`"))?;
        let res = match how {
            "source" => Resolution::Source,
            "project" => Resolution::Project,
            _ => return Err(format!("--resolve `{r}`: say `source` or `project`")),
        };
        d.resolutions.by_key.insert(key.to_string(), res);
    }
    d.resolutions.default = if args.take_source {
        Some(Resolution::Source)
    } else if args.keep_project {
        Some(Resolution::Project)
    } else {
        None
    };
    Ok(d)
}

fn ask_conflict(c: &Conflict) -> Option<Resolution> {
    print!(
        "{}\n  [s]ource `{}` / [p]roject `{}` / leave unresolved? ",
        c.message,
        c.source.as_deref().unwrap_or("(none)"),
        c.project.as_deref().unwrap_or("(none)")
    );
    let _ = std::io::stdout().flush();
    let mut line = String::new();
    std::io::stdin().lock().read_line(&mut line).ok()?;
    match line.trim().to_lowercase().as_str() {
        "s" | "source" => Some(Resolution::Source),
        "p" | "project" => Some(Resolution::Project),
        _ => None,
    }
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
            conflicts: &plan.conflicts,
            renames: &plan.renames,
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
    if !plan.conflicts.is_empty() {
        println!(
            "{} conflicts left unresolved; rerun with --resolve KEY=source|project (or --take-source / --keep-project)",
            plan.conflicts.len()
        );
    }
    if !plan.renames.is_empty() {
        println!("suggested renames not accepted; rerun with --accept-rename ID=NAME (or --accept-renames)");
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
    let mut decisions = match decisions_from(&args) {
        Ok(d) => d,
        Err(e) => {
            eprintln!("error: {e}");
            return exit(EXIT_ERRORS);
        }
    };
    let interactive = !args.check && !args.yes && !json;
    let mut plan = Plan::empty();
    for round in 0..3 {
        plan = match make_plan(&session, &args, &decisions) {
            Ok(p) => p,
            Err(diags) => {
                print_diagnostics(&diags, json, false);
                return exit(EXIT_ERRORS);
            }
        };
        // Renames first (they change which conflicts exist), then conflicts.
        let mut more = false;
        if round == 0 && args.accept_renames {
            for r in &plan.renames {
                decisions.renames.insert(r.id.clone(), r.to.clone());
                more = true;
            }
        } else if interactive && !plan.renames.is_empty() && round == 0 {
            for r in &plan.renames {
                if confirm(&format!(
                    "`{}` ({}) is gone and `{}` is new ({}% alike). Same table, renamed?",
                    r.id,
                    r.from.display(),
                    r.to.display(),
                    r.similarity
                )) {
                    decisions.renames.insert(r.id.clone(), r.to.clone());
                    more = true;
                }
            }
        } else if interactive && !plan.conflicts.is_empty() {
            for c in &plan.conflicts {
                if let Some(res) = ask_conflict(c) {
                    decisions.resolutions.by_key.insert(c.key.clone(), res);
                    more = true;
                }
            }
        }
        if !more {
            break;
        }
    }
    // unresolved conflicts need a decision: the rest applies, the exit says so
    let failed = plan.has_errors() || !plan.conflicts.is_empty();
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

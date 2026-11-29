//! `kpdb sync django`: a three-way merge between the Project, the Django
//! code and the stored Baseline (`sync/django.sync.toml`). The Plan is
//! shown first; it is applied on confirmation (`--yes`, or answering `y`),
//! and `--check` writes nothing.
//!
//! * changes to different attributes merge on their own; the same attribute
//!   changed differently is a conflict, reported in the Plan and left alone
//!   until `--prefer project|code` (all conflicts) or
//!   `--resolve KEY=project|code` (one) settles it;
//! * only the schema-bearing parts of models in the project's own
//!   `models.py` are patched; methods, comments and the rest stay
//!   byte-identical;
//! * a model added by hand is imported into the Project (and gets a
//!   `kpdb:<id>` marker); a Table new in the Project is generated into the
//!   code;
//! * deletions on either side are only reported unless `--allow-delete`;
//! * a failed apply leaves every file and the Baseline as they were.
//!
//! Exit codes: 0 when the Plan was shown (and applied, if confirmed) with
//! nothing left unresolved; 1 when there are errors, unresolved conflicts or
//! the user declined.

use std::io::{BufRead, Write};
use std::process::ExitCode;

use kpdb_core::command::Session;
use kpdb_core::sync::{Preferences, Side};
use kpdb_core::Diagnostic;
use kpdb_sync_django::sync::{plan_sync, SyncOptions, SyncPlan};
use serde::Serialize;

use crate::{exit, print_diagnostics, print_json, Common, EXIT_ERRORS, EXIT_OK};

#[derive(clap::Args)]
pub struct SyncArgs {
    /// Show the Plan and write nothing.
    #[arg(long)]
    pub check: bool,
    /// Apply the Plan without asking. With `--json`, nothing is asked: the
    /// Plan is applied only with `--yes`.
    #[arg(long, short = 'y')]
    pub yes: bool,
    /// Settle every conflict not named by `--resolve` with this side's value.
    #[arg(long, value_parser = ["project", "code"])]
    pub prefer: Option<String>,
    /// Settle one conflict: `KEY=project` or `KEY=code`. Repeatable.
    #[arg(long = "resolve", value_name = "KEY=project|code")]
    pub resolve: Vec<String>,
    /// Carry deletions over, in either direction (otherwise they are only
    /// reported).
    #[arg(long)]
    pub allow_delete: bool,
    /// The Django project folder, relative to the Project folder (default:
    /// the `path` of the manifest's only `django` Source).
    #[arg(long)]
    pub path: Option<String>,
    #[command(flatten)]
    pub common: Common,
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

fn options(args: &SyncArgs) -> Result<SyncOptions, String> {
    let mut prefs = Preferences::default();
    for r in &args.resolve {
        let (key, how) = r
            .split_once('=')
            .ok_or_else(|| format!("--resolve wants KEY=project|code, got `{r}`"))?;
        let side = Side::parse(how)
            .ok_or_else(|| format!("--resolve `{r}`: say `project` or `code`"))?;
        prefs.by_key.insert(key.to_string(), side);
    }
    prefs.default = args.prefer.as_deref().and_then(Side::parse);
    Ok(SyncOptions {
        path: args.path.clone(),
        prefs,
        allow_delete: args.allow_delete,
    })
}

#[derive(Serialize)]
struct Output<'a> {
    ok: bool,
    code_path: &'a str,
    /// Whether the sync was written to disk.
    applied: bool,
    project_changes: &'a [kpdb_core::plan::Change],
    code_changes: &'a [kpdb_sync_django::sync::CodeChange],
    conflicts: &'a [kpdb_core::merge::Conflict],
    diagnostics: &'a [Diagnostic],
    /// Files written (empty unless applied).
    written: &'a [String],
}

fn show(plan: &SyncPlan, applied: bool, written: &[String], json: bool) {
    if json {
        print_json(Output {
            ok: !plan.has_errors() && plan.conflicts.is_empty(),
            code_path: &plan.code_path,
            applied,
            project_changes: &plan.project_changes,
            code_changes: &plan.code_changes,
            conflicts: &plan.conflicts,
            diagnostics: &plan.diagnostics,
            written,
        });
        return;
    }
    if applied {
        println!("Synced `{}`:", plan.code_path);
        for f in written {
            println!("  wrote {f}");
        }
    }
    for d in &plan.diagnostics {
        print!("{}", d.render());
    }
    if !plan.conflicts.is_empty() {
        println!(
            "{} conflicts left unresolved; rerun with --resolve KEY=project|code (or --prefer project|code)",
            plan.conflicts.len()
        );
    }
}

pub fn run(args: SyncArgs) -> ExitCode {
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
    let opts = match options(&args) {
        Ok(o) => o,
        Err(e) => {
            eprintln!("error: {e}");
            return exit(EXIT_ERRORS);
        }
    };
    let plan = match plan_sync(&session, &opts) {
        Ok(p) => p,
        Err(diags) => {
            print_diagnostics(&diags, json, false);
            return exit(EXIT_ERRORS);
        }
    };
    let failed = plan.has_errors() || !plan.conflicts.is_empty();
    if !json {
        print!("{}", plan.render());
    }
    if plan.is_empty() {
        if !json {
            println!("Nothing to sync.");
        }
        let go = !args.check && plan.baseline_changes && (args.yes || !json);
        if !go {
            show(&plan, false, &[], json);
            return exit(if failed { EXIT_ERRORS } else { EXIT_OK });
        }
    } else if !args.check && !args.yes && !json {
        for d in &plan.diagnostics {
            print!("{}", d.render());
        }
        if !confirm(&format!("Apply {} changes?", plan.change_count())) {
            println!("Not applied.");
            return exit(EXIT_ERRORS);
        }
    } else if args.check || !args.yes {
        show(&plan, false, &[], json);
        return exit(if failed { EXIT_ERRORS } else { EXIT_OK });
    }
    match plan.apply(&mut session) {
        Ok(applied) => {
            let mut shown = plan;
            shown.diagnostics.extend(applied.diagnostics);
            show(&shown, true, &applied.written, json);
            exit(if failed { EXIT_ERRORS } else { EXIT_OK })
        }
        Err(diags) => {
            print_diagnostics(&diags, json, false);
            exit(EXIT_ERRORS)
        }
    }
}

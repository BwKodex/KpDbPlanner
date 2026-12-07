//! `kpdb sync django` and `kpdb sync ef`: a three-way merge between the
//! Project, the code and the stored Baseline (`sync/<target>.sync.toml`).
//! The Plan is shown first; it is applied on confirmation (`--yes`, or
//! answering `y`), and `--check` writes nothing. Both targets share the
//! flags and the behaviour below; they differ in how code is written (see
//! `kpdb_sync_django::sync` and `kpdb_ef::sync`): Django patches the user's
//! `models.py`, EF regenerates its fully owned `*.g.cs` files and never
//! touches hand-written partial files.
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
use serde::Serialize;

use crate::{exit, print_diagnostics, print_json, Common, EXIT_ERRORS, EXIT_OK};

/// What `kpdb sync` needs of a Target's sync: the same shape for Django and
/// EF, so one front end drives both.
trait TargetSync {
    type Plan: Planned;
    fn plan(
        session: &Session,
        path: Option<String>,
        prefs: Preferences,
        allow_delete: bool,
    ) -> Result<Self::Plan, Vec<Diagnostic>>;
}

type Applied = Result<(Vec<String>, Vec<Diagnostic>), Vec<Diagnostic>>;

trait Planned {
    fn code_path(&self) -> &str;
    fn project_changes(&self) -> &[kpdb_core::plan::Change];
    fn code_changes(&self) -> serde_json::Value;
    fn conflicts(&self) -> &[kpdb_core::merge::Conflict];
    fn diagnostics(&self) -> &[Diagnostic];
    fn diagnostics_mut(&mut self) -> &mut Vec<Diagnostic>;
    fn baseline_changes(&self) -> bool;
    fn is_empty(&self) -> bool;
    fn change_count(&self) -> usize;
    fn has_errors(&self) -> bool;
    fn render(&self) -> String;
    fn apply(&self, session: &mut Session) -> Applied;
}

macro_rules! target {
    ($name:ident, $krate:ident) => {
        pub struct $name;

        impl TargetSync for $name {
            type Plan = $krate::sync::SyncPlan;
            fn plan(
                session: &Session,
                path: Option<String>,
                prefs: Preferences,
                allow_delete: bool,
            ) -> Result<Self::Plan, Vec<Diagnostic>> {
                $krate::sync::plan_sync(
                    session,
                    &$krate::sync::SyncOptions {
                        path,
                        prefs,
                        allow_delete,
                    },
                )
            }
        }

        impl Planned for $krate::sync::SyncPlan {
            fn code_path(&self) -> &str {
                &self.code_path
            }
            fn project_changes(&self) -> &[kpdb_core::plan::Change] {
                &self.project_changes
            }
            fn code_changes(&self) -> serde_json::Value {
                serde_json::to_value(&self.code_changes).unwrap_or_default()
            }
            fn conflicts(&self) -> &[kpdb_core::merge::Conflict] {
                &self.conflicts
            }
            fn diagnostics(&self) -> &[Diagnostic] {
                &self.diagnostics
            }
            fn diagnostics_mut(&mut self) -> &mut Vec<Diagnostic> {
                &mut self.diagnostics
            }
            fn baseline_changes(&self) -> bool {
                self.baseline_changes
            }
            fn is_empty(&self) -> bool {
                $krate::sync::SyncPlan::is_empty(self)
            }
            fn change_count(&self) -> usize {
                $krate::sync::SyncPlan::change_count(self)
            }
            fn has_errors(&self) -> bool {
                $krate::sync::SyncPlan::has_errors(self)
            }
            fn render(&self) -> String {
                $krate::sync::SyncPlan::render(self)
            }
            fn apply(&self, session: &mut Session) -> Applied {
                $krate::sync::SyncPlan::apply(self, session).map(|a| (a.written, a.diagnostics))
            }
        }
    };
}
target!(Django, kpdb_sync_django);
target!(Ef, kpdb_ef);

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
    /// The code folder to sync with (the Django project or the EF code),
    /// relative to the Project folder (default: the `path` of the manifest's
    /// only Source of this Target).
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

fn preferences(args: &SyncArgs) -> Result<Preferences, String> {
    let mut prefs = Preferences::default();
    for r in &args.resolve {
        let (key, how) = r
            .split_once('=')
            .ok_or_else(|| format!("--resolve wants KEY=project|code, got `{r}`"))?;
        let side =
            Side::parse(how).ok_or_else(|| format!("--resolve `{r}`: say `project` or `code`"))?;
        prefs.by_key.insert(key.to_string(), side);
    }
    prefs.default = args.prefer.as_deref().and_then(Side::parse);
    Ok(prefs)
}

#[derive(Serialize)]
struct Output<'a> {
    ok: bool,
    code_path: &'a str,
    /// Whether the sync was written to disk.
    applied: bool,
    project_changes: &'a [kpdb_core::plan::Change],
    code_changes: serde_json::Value,
    conflicts: &'a [kpdb_core::merge::Conflict],
    diagnostics: &'a [Diagnostic],
    /// Files written (empty unless applied).
    written: &'a [String],
}

fn show(plan: &impl Planned, applied: bool, written: &[String], json: bool) {
    if json {
        print_json(Output {
            ok: !plan.has_errors() && plan.conflicts().is_empty(),
            code_path: plan.code_path(),
            applied,
            project_changes: plan.project_changes(),
            code_changes: plan.code_changes(),
            conflicts: plan.conflicts(),
            diagnostics: plan.diagnostics(),
            written,
        });
        return;
    }
    if applied {
        println!("Synced `{}`:", plan.code_path());
        for f in written {
            println!("  wrote {f}");
        }
    }
    for d in plan.diagnostics() {
        print!("{}", d.render());
    }
    if !plan.conflicts().is_empty() {
        println!(
            "{} conflicts left unresolved; rerun with --resolve KEY=project|code (or --prefer project|code)",
            plan.conflicts().len()
        );
    }
}

pub fn run_django(args: SyncArgs) -> ExitCode {
    run::<Django>(args)
}

pub fn run_ef(args: SyncArgs) -> ExitCode {
    run::<Ef>(args)
}

fn run<E: TargetSync>(args: SyncArgs) -> ExitCode {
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
    let prefs = match preferences(&args) {
        Ok(o) => o,
        Err(e) => {
            eprintln!("error: {e}");
            return exit(EXIT_ERRORS);
        }
    };
    let plan = match E::plan(&session, args.path.clone(), prefs, args.allow_delete) {
        Ok(p) => p,
        Err(diags) => {
            print_diagnostics(&diags, json, false);
            return exit(EXIT_ERRORS);
        }
    };
    let failed = plan.has_errors() || !plan.conflicts().is_empty();
    if !json {
        print!("{}", plan.render());
    }
    if plan.is_empty() {
        if !json {
            println!("Nothing to sync.");
        }
        let go = !args.check && plan.baseline_changes() && (args.yes || !json);
        if !go {
            show(&plan, false, &[], json);
            return exit(if failed { EXIT_ERRORS } else { EXIT_OK });
        }
    } else if !args.check && !args.yes && !json {
        for d in plan.diagnostics() {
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
        Ok((written, extra)) => {
            let mut shown = plan;
            shown.diagnostics_mut().extend(extra);
            show(&shown, true, &written, json);
            exit(if failed { EXIT_ERRORS } else { EXIT_OK })
        }
        Err(diags) => {
            print_diagnostics(&diags, json, false);
            exit(EXIT_ERRORS)
        }
    }
}

//! Planning an `import` of an EF Source: static parsing by default; the EF
//! tools' SQL script only on `--run-ef-tools`, after the warning and an
//! explicit confirmation (`--confirm-run-project-code`, or answering `y`).
//! `--yes` applies the Plan; it never confirms running project code.

use std::io::{BufRead, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;

use kpdb_core::command::Session;
use kpdb_core::plan::{Decisions, Plan};
use kpdb_core::{Diagnostic, Severity};

use crate::import_cmd::ImportArgs;

/// Asked and answered once per run: `import` plans again after each round of
/// rename and conflict answers, and neither the question nor the tools
/// should repeat.
static CONFIRMED: AtomicBool = AtomicBool::new(false);

struct RunOnce;

impl kpdb_ef::tools::ToolRunner for RunOnce {
    fn script(&self, project_dir: &Path, source_dir: &Path) -> Result<String, String> {
        static SCRIPT: OnceLock<Result<String, String>> = OnceLock::new();
        SCRIPT
            .get_or_init(|| kpdb_ef::tools::DotnetEf.script(project_dir, source_dir))
            .clone()
    }
}

fn ask(question: &str) -> bool {
    print!("{question} [y/N] ");
    let _ = std::io::stdout().flush();
    let mut line = String::new();
    if std::io::stdin().lock().read_line(&mut line).is_err() {
        return false;
    }
    matches!(line.trim().to_lowercase().as_str(), "y" | "yes")
}

fn error(message: String) -> Vec<Diagnostic> {
    vec![Diagnostic {
        severity: Severity::Error,
        code: kpdb_core::import::codes::BAD_SOURCE,
        message,
        file: None,
        line: None,
        id_path: None,
    }]
}

/// The Plan of Source `args.source`, by the reader its kind needs.
pub fn plan(
    session: &Session,
    args: &ImportArgs,
    decisions: &Decisions,
) -> Result<Plan, Vec<Diagnostic>> {
    let kind = session
        .project()
        .manifest
        .sources
        .get(&args.source)
        .map(|c| c.kind.as_str());
    if kind != Some(kpdb_ef::KIND) {
        if args.run_ef_tools {
            return Err(error(format!(
                "`--run-ef-tools` needs a source of kind `{}`",
                kpdb_ef::KIND
            )));
        }
        return kpdb_core::import::plan_source_with(session, &args.source, decisions);
    }
    if !args.run_ef_tools {
        return kpdb_ef::plan_source_with(session, &args.source, decisions);
    }
    let json = args.common.json;
    let mut confirmed = args.confirm_run_project_code || CONFIRMED.load(Ordering::SeqCst);
    if !confirmed && !json {
        println!("Warning: {}", kpdb_ef::tools::WARNING);
        confirmed = ask("Run the EF tools now?");
        if confirmed {
            CONFIRMED.store(true, Ordering::SeqCst);
        } else {
            println!("Not run.");
        }
    }
    kpdb_ef::tools::plan_via_tools_with(
        session,
        &args.source,
        confirmed,
        &RunOnce,
        decisions,
    )
}

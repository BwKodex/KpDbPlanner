//! Planning an `import` of an EF Source: static parsing by default; the EF
//! tools' SQL script only on `--run-ef-tools`, after the warning and an
//! explicit confirmation (`--confirm-run-project-code`, or answering `y`).
//! `--yes` applies the Plan; it never confirms running project code.

use std::io::{BufRead, Write};

use kpdb_core::command::Session;
use kpdb_core::plan::Plan;
use kpdb_core::{Diagnostic, Severity};

use crate::import_cmd::ImportArgs;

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
pub fn plan(session: &Session, args: &ImportArgs) -> Result<Plan, Vec<Diagnostic>> {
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
        return kpdb_core::import::plan_source(session, &args.source);
    }
    if !args.run_ef_tools {
        return kpdb_ef::plan_source(session, &args.source);
    }
    let json = args.common.json;
    let mut confirmed = args.confirm_run_project_code;
    if !confirmed && !json {
        println!("Warning: {}", kpdb_ef::tools::WARNING);
        confirmed = ask("Run the EF tools now?");
        if !confirmed {
            println!("Not run.");
        }
    }
    kpdb_ef::tools::plan_via_tools(session, &args.source, confirmed, &kpdb_ef::tools::DotnetEf)
}

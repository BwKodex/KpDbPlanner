//! The opt-in path (ADR 0004): run the EF tools to get the migrations SQL
//! script and import that with the DDL reader. This builds and executes the
//! user's project (`dotnet ef` runs application code at design time), so it
//! never happens by default and only with explicit confirmation.

use std::path::Path;
use std::process::Command;

use kpdb_core::command::Session;
use kpdb_core::import::{self, ReadResult, SqlFile};
use kpdb_core::plan::{import as planner, Decisions, Plan};
use kpdb_core::tool::{run_checked, ToolError};
use kpdb_core::{Diagnostic, Severity};

use crate::codes;
use crate::source::{bad, config, existing_baseline};

/// What the user must be told before confirming.
pub const WARNING: &str = "This will build and run your project: `dotnet ef migrations script` \
executes your application code (the DbContext and its startup) at design time. Only continue for \
a project you trust, with the .NET SDK and the `dotnet-ef` tool installed.";

/// Runs the EF tools. A seam so tests (and other hosts) can supply the
/// script without a .NET toolchain.
pub trait ToolRunner {
    /// The SQL script of all migrations. `project_dir` is the Project
    /// folder; `source_dir` the folder of the Source's C# code.
    fn script(&self, project_dir: &Path, source_dir: &Path) -> Result<String, ToolError>;
}

/// `dotnet ef migrations script`, run in the Source's folder. The program
/// is `dotnet` unless the `KPDB_DOTNET` environment variable names another.
pub struct DotnetEf;

impl ToolRunner for DotnetEf {
    fn script(&self, _project_dir: &Path, source_dir: &Path) -> Result<String, ToolError> {
        // A private (0700) folder made exclusively: nobody else can plant or
        // read the script file, and it is removed when `dir` drops.
        let dir = tempfile::Builder::new()
            .prefix("kpdb-ef-script-")
            .tempdir()
            .map_err(|e| ToolError::Output(format!("cannot create a temporary folder: {e}")))?;
        let out = dir.path().join("script.sql");
        let program = std::env::var("KPDB_DOTNET").unwrap_or_else(|_| "dotnet".into());
        run_checked(
            Command::new(&program)
                .args(["ef", "migrations", "script", "--output"])
                .arg(&out)
                .current_dir(source_dir),
            &format!("{program} ef migrations script"),
        )?;
        std::fs::read_to_string(&out)
            .map_err(|e| ToolError::Output(format!("the EF tools wrote no readable script: {e}")))
    }
}

fn diag(severity: Severity, code: &'static str, message: String) -> Diagnostic {
    Diagnostic {
        severity,
        code,
        message,
        file: None,
        line: None,
        id_path: None,
    }
}

/// Plan the import of EF Source `name` from the SQL the EF tools produce.
/// `confirmed` must be true, or nothing runs: the caller (the CLI) shows
/// [`WARNING`] and asks. The Plan's report starts with a warning that the
/// SQL came from running project code.
pub fn plan_via_tools(
    session: &Session,
    name: &str,
    confirmed: bool,
    runner: &dyn ToolRunner,
) -> Result<Plan, Vec<Diagnostic>> {
    plan_via_tools_with(session, name, confirmed, runner, &Decisions::default())
}

/// [`plan_via_tools`] with the user's answers to an earlier round.
pub fn plan_via_tools_with(
    session: &Session,
    name: &str,
    confirmed: bool,
    runner: &dyn ToolRunner,
    decisions: &Decisions,
) -> Result<Plan, Vec<Diagnostic>> {
    let cfg = config(session, name)?;
    let Some(read) = import::reader_for(&cfg.dialect) else {
        return Err(bad(format!(
            "source `{name}`: no DDL reader for dialect `{}` yet, so the EF tools' script cannot be imported",
            cfg.dialect
        )));
    };
    let Some(rel) = &cfg.path else {
        return Err(bad(format!("source `{name}` has no `path`")));
    };
    if !confirmed {
        return Err(vec![diag(
            Severity::Error,
            codes::NOT_CONFIRMED,
            format!("not run: confirmation is required. {WARNING}"),
        )]);
    }
    let root = session.dir().join(rel);
    let source_dir = if root.is_file() {
        root.parent().unwrap_or(session.dir()).to_path_buf()
    } else {
        root
    };
    let script = runner
        .script(session.dir(), &source_dir)
        .map_err(|e| vec![diag(Severity::Error, codes::TOOLS_FAILED, e.to_string())])?;
    let mut result: ReadResult = read(&[SqlFile {
        path: "(EF tools script)".into(),
        text: script,
    }]);
    result
        .model
        .objects
        .retain(|o| !o.name.name.eq_ignore_ascii_case("__EFMigrationsHistory"));
    let mut extra = vec![diag(
        Severity::Warning,
        codes::RAN_PROJECT_CODE,
        "this SQL came from running your project's code through the EF tools".into(),
    )];
    let existing = existing_baseline(session, name, &mut extra);
    let mut plan = planner::plan_with(
        session.project(),
        name,
        cfg,
        result,
        existing.as_ref(),
        decisions,
    );
    extra.append(&mut plan.diagnostics);
    plan.diagnostics = extra;
    Ok(plan)
}

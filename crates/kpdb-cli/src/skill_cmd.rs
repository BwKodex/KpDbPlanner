//! `skill install`: save the Agent skill into the repository.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use kpdb_core::skill::{self, InstallOptions};
use serde::Serialize;

use crate::{exit, print_diagnostics, print_json, Common, EXIT_ERRORS, EXIT_OK};

#[derive(clap::Subcommand)]
pub enum SkillCommand {
    /// Save the Agent skill into the repository (default: `.agents/skills/` at
    /// the repository root) and print an instruction block for your agent's
    /// instructions file. Never edits your own files; an edited copy is kept
    /// unless `--force`.
    Install(InstallArgs),
}

#[derive(clap::Args)]
pub struct InstallArgs {
    /// Skills folder to save into (the skill gets its own subfolder). Default:
    /// `.agents/skills` at the git root above the Project, else in the Project
    /// folder.
    #[arg(long)]
    destination: Option<PathBuf>,
    /// Overwrite a copy that no longer has its marker line.
    #[arg(long)]
    force: bool,
    #[command(flatten)]
    common: Common,
}

#[derive(Serialize)]
struct FileJson {
    path: String,
    outcome: &'static str,
}

#[derive(Serialize)]
struct InstallOk<'a> {
    ok: bool,
    skill_dir: String,
    files: Vec<FileJson>,
    #[serde(skip_serializing_if = "Option::is_none")]
    message: Option<&'a str>,
    instruction_block: &'a str,
}

pub fn run(command: SkillCommand) -> ExitCode {
    match command {
        SkillCommand::Install(args) => install(args),
    }
}

/// A path as shown to the user: relative to the Project folder when inside it.
fn shown(p: &Path, project: &Path) -> String {
    let dir = if project.is_file() {
        project.parent().unwrap_or(Path::new("."))
    } else {
        project
    };
    let abs = std::path::absolute(dir).unwrap_or_else(|_| dir.to_path_buf());
    p.strip_prefix(&abs)
        .unwrap_or(p)
        .display()
        .to_string()
        .replace('\\', "/")
}

fn install(args: InstallArgs) -> ExitCode {
    let json = args.common.json;
    let project = &args.common.project;
    let opts = InstallOptions {
        destination: args.destination,
        force: args.force,
    };
    let report = match skill::install(project, &opts) {
        Ok(r) => r,
        Err(d) => {
            print_diagnostics(&[d], json, false);
            return exit(EXIT_ERRORS);
        }
    };
    let refused = report.refused_message();
    if json {
        print_json(InstallOk {
            ok: refused.is_none(),
            skill_dir: shown(&report.skill_dir, project),
            files: report
                .files
                .iter()
                .map(|f| FileJson {
                    path: shown(&f.path, project),
                    outcome: f.outcome.as_str(),
                })
                .collect(),
            message: refused.as_deref(),
            instruction_block: &report.instruction_block,
        });
    } else {
        for f in &report.files {
            println!("  {} {}", f.outcome.as_str(), shown(&f.path, project));
        }
        if let Some(msg) = &refused {
            eprintln!("error: {msg}");
            return exit(EXIT_ERRORS);
        }
        if report
            .files
            .iter()
            .all(|f| f.outcome == skill::FileOutcome::Unchanged)
        {
            println!("The Agent skill is already up to date.");
        }
        println!(
            "\nPaste this into your agent's instructions file (kpdb does not edit it for you):\n"
        );
        println!("{}", report.instruction_block);
    }
    exit(if refused.is_some() {
        EXIT_ERRORS
    } else {
        EXIT_OK
    })
}

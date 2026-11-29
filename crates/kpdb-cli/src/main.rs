use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand};

/// Exit codes: 0 ok, 1 errors found, 2 usage (clap's own usage-error code).
const EXIT_OK: u8 = 0;
const EXIT_ERRORS: u8 = 1;

#[derive(Parser)]
#[command(name = "kpdb", version, about = "KpDbPlanner command-line tool")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Check a Project and report Diagnostics.
    Validate {
        /// Project folder or manifest file.
        #[arg(default_value = ".")]
        path: PathBuf,
    },
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    match cli.command {
        Command::Validate { path } => {
            let opened = kpdb_core::open(&path);
            if opened.diagnostics.is_empty() {
                println!("OK: no problems found");
            }
            for d in &opened.diagnostics {
                print!("{}", d.render());
            }
            ExitCode::from(if opened.has_errors() { EXIT_ERRORS } else { EXIT_OK })
        }
    }
}

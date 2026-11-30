//! Running an outside tool (`dotnet ef`, `manage.py sqlmigrate`): start it,
//! check the exit status, and report a failure with the tail of its stderr.

use std::process::{Command, Output};

/// Why a tool run failed. Messages are kept as text so the error is `Clone`
/// (callers cache it).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ToolError {
    /// The program could not be started.
    Spawn { program: String, message: String },
    /// The program ran and exited unsuccessfully.
    Failed {
        program: String,
        status: String,
        stderr_tail: String,
    },
    /// The program ran but its result could not be used.
    Output(String),
}

impl std::fmt::Display for ToolError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ToolError::Spawn { program, message } => {
                write!(f, "could not run `{program}`: {message}")
            }
            ToolError::Failed {
                program,
                status,
                stderr_tail,
            } => write!(f, "`{program}` failed ({status}): {stderr_tail}"),
            ToolError::Output(m) => f.write_str(m),
        }
    }
}

impl std::error::Error for ToolError {}

/// Run `cmd` to completion. `program` names it in errors (`dotnet ef
/// migrations script`, not just `dotnet`).
pub fn run_checked(cmd: &mut Command, program: &str) -> Result<Output, ToolError> {
    let output = cmd.output().map_err(|e| ToolError::Spawn {
        program: program.to_string(),
        message: e.to_string(),
    })?;
    if output.status.success() {
        return Ok(output);
    }
    let err = String::from_utf8_lossy(&output.stderr);
    let mut tail: Vec<&str> = err.lines().rev().take(5).collect();
    tail.reverse();
    Err(ToolError::Failed {
        program: program.to_string(),
        status: output.status.to_string(),
        stderr_tail: tail.join(" "),
    })
}

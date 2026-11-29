//! Running an outside tool and turning a failure into one readable error.
use std::process::Command;

use kpdb_core::tool::{run_checked, ToolError};

#[test]
fn a_program_that_cannot_start_is_a_spawn_error() {
    let err = run_checked(
        &mut Command::new("kpdb-no-such-program"),
        "kpdb-no-such-program",
    )
    .unwrap_err();
    assert!(matches!(err, ToolError::Spawn { .. }), "{err:?}");
    assert!(err
        .to_string()
        .starts_with("could not run `kpdb-no-such-program`"));
}

#[cfg(unix)]
#[test]
fn a_failing_tool_reports_the_tail_of_its_stderr() {
    let mut cmd = Command::new("sh");
    cmd.args([
        "-c",
        "for i in 1 2 3 4 5 6 7; do echo line$i >&2; done; exit 3",
    ]);
    let err = run_checked(&mut cmd, "sh").unwrap_err();
    let text = err.to_string();
    assert!(matches!(err, ToolError::Failed { .. }));
    assert!(text.contains("line7") && text.contains("line3"), "{text}");
    assert!(!text.contains("line2"), "only the last 5 lines: {text}");
}

#[cfg(unix)]
#[test]
fn a_succeeding_tool_returns_its_output() {
    let out = run_checked(Command::new("sh").args(["-c", "printf hi"]), "sh").unwrap();
    assert_eq!(out.stdout, b"hi");
}

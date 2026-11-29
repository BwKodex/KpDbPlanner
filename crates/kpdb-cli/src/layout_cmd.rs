//! `kpdb layout arrange`: auto-arrange a Layout.

use std::process::ExitCode;

use kpdb_core::auto_arrange::{ArrangePlan, Options, Progress};
use kpdb_core::command::Session;
use kpdb_core::Diagnostic;
use serde::Serialize;

use crate::{exit, print_diagnostics, print_json, Common, EXIT_ERRORS, EXIT_OK};

#[derive(clap::Subcommand)]
pub enum LayoutCommand {
    /// Arrange Tables and Groups automatically (relationship-aware, no
    /// overlaps, snapped to the grid) and write the positions to a Layout.
    Arrange(ArrangeArgs),
}

#[derive(clap::Args)]
pub struct ArrangeArgs {
    /// Arrange only the subtree of this Group (default: the whole Project).
    #[arg(long)]
    group: Option<String>,
    /// Keep every position that already exists; place only Objects and
    /// Groups without an entry.
    #[arg(long)]
    keep_existing: bool,
    /// The Layout to write (default: the Project's default Layout, else
    /// `default`).
    #[arg(long)]
    layout: Option<String>,
    /// Print progress (Groups arranged so far) to standard error.
    #[arg(long)]
    progress: bool,
    #[command(flatten)]
    common: Common,
}

#[derive(Serialize)]
struct ArrangeOk<'a> {
    ok: bool,
    layout: &'a str,
    group: Option<&'a str>,
    keep_existing: bool,
    entries_written: usize,
    files: &'a [String],
}

pub fn run(cmd: LayoutCommand) -> ExitCode {
    match cmd {
        LayoutCommand::Arrange(args) => arrange(args),
    }
}

fn fail(diags: &[Diagnostic], json: bool) -> ExitCode {
    print_diagnostics(diags, json, false);
    exit(EXIT_ERRORS)
}

fn arrange(args: ArrangeArgs) -> ExitCode {
    let json = args.common.json;
    let mut session = match Session::open(&args.common.project) {
        Ok(s) => s,
        Err(diags) => return fail(&diags, json),
    };
    if session.diagnostics().iter().any(Diagnostic::is_error) {
        return fail(session.diagnostics(), json);
    }
    let layout = args
        .layout
        .clone()
        .or_else(|| session.active_layout().map(String::from))
        .unwrap_or_else(|| "default".to_string());
    let resolved = session.resolve_layout(Some(&layout));
    let plan = match ArrangePlan::new(
        session.project(),
        &resolved,
        &layout,
        args.group.as_deref(),
        args.keep_existing,
    ) {
        Ok(p) => p,
        Err(d) => return fail(&[d], json),
    };
    let mut report =
        |p: Progress| eprintln!("arranged {}/{} groups", p.groups_done, p.groups_total);
    let mut opts = Options::default();
    if args.progress {
        opts.progress = Some(&mut report);
    }
    let cmd = match plan.run(&mut opts) {
        Ok(c) => c,
        Err(d) => return fail(&[d], json),
    };
    let applied = match session.apply(&cmd) {
        Ok(a) => a,
        Err(r) => return fail(&r.diagnostics, json),
    };
    if let Err(e) = session.save() {
        let d = match e {
            kpdb_core::command::SaveError::Io(d) => d,
            kpdb_core::command::SaveError::ChangedOnDisk(files) => Diagnostic {
                severity: kpdb_core::Severity::Error,
                code: kpdb_core::command::codes::CHANGED_ON_DISK,
                message: format!("changed on disk since it was loaded: {}", files.join(", ")),
                file: None,
                line: None,
                id_path: None,
            },
        };
        return fail(&[d], json);
    }
    if json {
        print_json(ArrangeOk {
            ok: true,
            layout: &layout,
            group: args.group.as_deref(),
            keep_existing: args.keep_existing,
            entries_written: cmd.entries.len(),
            files: &applied.files,
        });
    } else {
        println!(
            "Arranged {} entries in Layout `{layout}`",
            cmd.entries.len()
        );
        for f in &applied.files {
            println!("  wrote {f}");
        }
    }
    exit(EXIT_OK)
}

//! `kpdb import` for a live-database Source (`kind = "database"`): find the
//! connection (flag or environment, never the manifest), read the catalog
//! with progress on stderr and Ctrl-C to cancel, and hand the result to the
//! same planner as every other Source. A cancelled or failed read yields no
//! Plan, so the Project is never touched.

use std::io::Write;
use std::sync::OnceLock;

use kpdb_core::command::Session;
use kpdb_core::import::live::{live_source, KIND};
use kpdb_core::plan::{Decisions, Plan};
use kpdb_core::Diagnostic;
use kpdb_introspect::{CancelToken, Control, Progress, ReadOptions, Request};

use crate::import_cmd::ImportArgs;

/// One token for the process: Ctrl-C sets it.
fn cancel_token() -> &'static CancelToken {
    static TOKEN: OnceLock<CancelToken> = OnceLock::new();
    TOKEN.get_or_init(|| {
        let t = CancelToken::new();
        let handler = t.clone();
        // Failing to install the handler only costs the nicety of a clean
        // cancel; Ctrl-C then ends the process, which also leaves the
        // Project untouched.
        let _ = ctrlc::set_handler(move || handler.cancel());
        t
    })
}

/// The Plan of live Source `args.source`, or `None` when that Source is not
/// a live one (the caller then treats it as a DDL Source).
pub fn plan(
    session: &Session,
    args: &ImportArgs,
    decisions: &Decisions,
) -> Option<Result<Plan, Vec<Diagnostic>>> {
    let known = session.project().manifest.sources.get(&args.source)?;
    if known.kind != KIND {
        return None;
    }
    Some(read_and_plan(session, args, decisions))
}

fn read_and_plan(
    session: &Session,
    args: &ImportArgs,
    decisions: &Decisions,
) -> Result<Plan, Vec<Diagnostic>> {
    let cfg = live_source(session, &args.source)?;
    let path = cfg
        .path
        .as_ref()
        .map(|p| session.dir().join(p).to_string_lossy().into_owned());
    let request = Request {
        source: &args.source,
        dialect: &cfg.dialect,
        connection: cfg.connection.as_deref(),
        url: args.url.as_deref(),
        path: path.as_deref(),
    };
    let fail = |e: kpdb_introspect::IntrospectError| vec![e.to_diagnostic()];
    let location =
        kpdb_introspect::resolve_location(&request, &|k| std::env::var(k).ok()).map_err(fail)?;
    let mut reader = kpdb_introspect::connect(&cfg.dialect, &location).map_err(fail)?;

    let opts = ReadOptions {
        include: cfg.include.clone(),
        exclude: cfg.exclude.clone(),
        batch_size: args.batch_size.unwrap_or(ReadOptions::default().batch_size),
    };
    let mut progress = |p: &Progress| {
        let mut err = std::io::stderr().lock();
        let _ = match p {
            Progress::Listed { total } => writeln!(err, "found {total} objects"),
            Progress::Reading { done, total } => writeln!(err, "read {done}/{total}"),
        };
    };
    let mut ctl = Control {
        cancel: cancel_token(),
        progress: &mut progress,
    };
    let read = reader.read(&opts, &mut ctl).map_err(fail)?;
    kpdb_core::import::live::plan_live_with(session, &args.source, read, decisions)
}

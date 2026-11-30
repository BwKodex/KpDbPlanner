//! Planning the import of a live-database Source. Core never connects to a
//! database (the drivers live in `kpdb-introspect`): the caller reads the
//! catalog into a [`ReadResult`] and hands it here, and this turns it into a
//! Plan exactly as for a DDL Source, so a live database and the same schema
//! as DDL give the same Project.

use super::{codes, ReadResult};
use crate::command::Session;
use crate::diagnostic::{Diagnostic, Severity};
use crate::model::SourceConfig;
use crate::plan::{Decisions, Plan};

/// The `kind` of a Source that is a running database.
pub const KIND: &str = "database";

fn bad(message: String) -> Vec<Diagnostic> {
    vec![Diagnostic {
        severity: Severity::Error,
        code: codes::BAD_SOURCE,
        message,
        file: None,
        line: None,
        id_path: None,
    }]
}

/// The live Source `name` of the Session's Project, for the caller to read
/// from. `Err` when it is unknown, not a live Source, or badly named.
pub fn live_source<'a>(
    session: &'a Session,
    name: &str,
) -> Result<&'a SourceConfig, Vec<Diagnostic>> {
    let sources = &session.project().manifest.sources;
    let Some(cfg) = sources.get(name) else {
        let known: Vec<&str> = sources.keys().map(String::as_str).collect();
        return Err(bad(format!(
            "no source named `{name}` in the manifest (known: {})",
            if known.is_empty() {
                "none".to_string()
            } else {
                known.join(", ")
            }
        )));
    };
    if cfg.kind != KIND {
        return Err(bad(format!(
            "source `{name}` has kind `{}`, not `{KIND}`",
            cfg.kind
        )));
    }
    if name.is_empty()
        || !name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-')
    {
        return Err(bad(format!(
            "source name `{name}` must use lowercase letters, digits, `_` and `-` (it names the Baseline file)"
        )));
    }
    Ok(cfg)
}

/// Plan the import of live Source `name` from what was read. Writes nothing.
pub fn plan_live(session: &Session, name: &str, read: ReadResult) -> Result<Plan, Vec<Diagnostic>> {
    plan_live_with(session, name, read, &Decisions::default())
}

/// [`plan_live`] with the user's answers to an earlier round: accepted
/// renames and conflict resolutions. Same merge path as `plan_source_with`.
pub fn plan_live_with(
    session: &Session,
    name: &str,
    read: ReadResult,
    decisions: &Decisions,
) -> Result<Plan, Vec<Diagnostic>> {
    let cfg = live_source(session, name)?;
    Ok(super::source::plan_read(
        session, name, cfg, read, decisions,
    ))
}

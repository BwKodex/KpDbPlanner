//! Project lifecycle: creating a new Project (`kpdb init`).

use std::fs;
use std::path::Path;

use crate::diagnostic::{Diagnostic, Severity};
use crate::project::{CURRENT_FORMAT_VERSION, MANIFEST_FILE};

/// Diagnostic codes for lifecycle and versioning (KP0500-KP0599).
pub mod codes {
    /// `init` refused: the folder already holds a Project, or a write failed.
    pub const INIT_REFUSED: &str = "KP0500";
    /// `migrate`: no chain of steps leads to the target version.
    pub const NO_MIGRATION_PATH: &str = "KP0501";
    /// `migrate`: a file could not be read, edited or written; nothing changed.
    pub const MIGRATE_FAILED: &str = "KP0502";
    /// `schema`: no schema is published for the requested format version.
    pub const UNKNOWN_SCHEMA_VERSION: &str = "KP0503";
}

/// The generated agent guide, written next to the manifest.
pub const GUIDE_FILE: &str = "KPDB_GUIDE.md";

/// The `generator` value stamped into manifests this build creates.
pub fn generator() -> String {
    format!("kpdb {}", env!("CARGO_PKG_VERSION"))
}

#[derive(Debug, Default, Clone)]
pub struct InitOptions {
    pub name: Option<String>,
    pub dialects: Vec<String>,
}

/// Files created, relative to the Project folder.
#[derive(Debug, Default)]
pub struct InitReport {
    pub written: Vec<String>,
}

pub fn lifecycle_diag(code: &'static str, message: String) -> Diagnostic {
    Diagnostic {
        severity: Severity::Error,
        code,
        message,
        file: None,
        line: None,
        id_path: None,
    }
}

fn quote(s: &str) -> String {
    toml_edit::Value::from(s).to_string()
}

fn manifest_text(opts: &InitOptions) -> String {
    let mut s = format!(
        "format_version = {CURRENT_FORMAT_VERSION}\ngenerator = {}\n",
        quote(&generator())
    );
    if let Some(name) = &opts.name {
        s.push_str(&format!("name = {}\n", quote(name)));
    }
    if !opts.dialects.is_empty() {
        let list: Vec<String> = opts.dialects.iter().map(|d| quote(d)).collect();
        s.push_str(&format!("dialects = [{}]\n", list.join(", ")));
    }
    s
}

/// First line of a guide kpdb wrote. `kpdb migrate` refreshes a guide only
/// when it starts with this line, so a `KPDB_GUIDE.md` of the user's own (or
/// one whose marker line was deleted to keep edits) is never overwritten.
pub const GUIDE_MARKER: &str =
    "<!-- kpdb-agent-guide: written by `kpdb init`, refreshed by `kpdb migrate`; delete this line to keep your own edits -->";

/// The agent guide text for a Project at `format_version`.
pub fn guide_text(format_version: u32) -> String {
    include_str!("guide.md")
        .replace("{marker}", GUIDE_MARKER)
        .replace("{version}", &format_version.to_string())
}

/// The refreshed guide for the Project in `dir`, as a change, when the
/// folder holds a guide that starts with [`GUIDE_MARKER`] and its text is
/// out of date. A missing guide is not created; an unmarked one is left alone.
pub(crate) fn guide_refresh(dir: &Path, format_version: u32) -> Option<crate::migrate::FileChange> {
    let before = fs::read_to_string(dir.join(GUIDE_FILE)).ok()?;
    if !before.starts_with(GUIDE_MARKER) {
        return None;
    }
    let after = guide_text(format_version);
    (after != before).then(|| crate::migrate::FileChange {
        file: GUIDE_FILE.into(),
        before,
        after,
    })
}

/// Create a new Project in `dir` (created when missing). Refuses to touch a
/// folder that already holds a manifest.
pub fn init(dir: &Path, opts: &InitOptions) -> Result<InitReport, Diagnostic> {
    for d in &opts.dialects {
        if !crate::model::DIALECTS.contains(&d.as_str()) {
            return Err(lifecycle_diag(
                codes::INIT_REFUSED,
                format!(
                    "unknown dialect `{d}`; expected one of {}",
                    crate::model::DIALECTS.join(", ")
                ),
            ));
        }
    }
    let manifest = dir.join(MANIFEST_FILE);
    if manifest.exists() {
        return Err(lifecycle_diag(
            codes::INIT_REFUSED,
            format!("{MANIFEST_FILE} already exists; not overwriting"),
        ));
    }
    let io =
        |what: &str, e: std::io::Error| lifecycle_diag(codes::INIT_REFUSED, format!("{what}: {e}"));
    fs::create_dir_all(dir).map_err(|e| io("create Project folder", e))?;
    fs::write(&manifest, manifest_text(opts)).map_err(|e| io("write manifest", e))?;
    fs::write(dir.join(GUIDE_FILE), guide_text(CURRENT_FORMAT_VERSION))
        .map_err(|e| io("write agent guide", e))?;
    Ok(InitReport {
        written: vec![MANIFEST_FILE.into(), GUIDE_FILE.into()],
    })
}

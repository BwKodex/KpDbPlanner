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

pub(crate) fn lifecycle_diag(code: &'static str, message: String) -> Diagnostic {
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

fn guide_text() -> String {
    format!(
        "# Working with this KpDbPlanner Project\n\
\n\
This folder is a KpDbPlanner Project: a database schema stored as TOML.\n\
\n\
Format: `format_version = {v}` (see `kpdb.toml`). A kpdb build that only\n\
knows older versions refuses to open this Project; `kpdb migrate` upgrades\n\
a Project written by an older kpdb.\n\
\n\
## Layout\n\
\n\
- `kpdb.toml` is the manifest. It holds `format_version`, `generator`, the\n\
  Project `name`, the target `dialects`, and the Groups and Objects.\n\
- Objects live in `[tables.<id>]`, `[views.<id>]`, `[procedures.<id>]`,\n\
  `[triggers.<id>]`, `[sequences.<id>]` and `[enums.<id>]`. The `<id>` is an\n\
  immutable slug: lowercase letters, digits and `_`. Never change an Id.\n\
- Fields of a Table are `[tables.<id>.fields.<field_id>]` with a Logical\n\
  `type` (boolean, integer, decimal, float, string, binary, date, time,\n\
  datetime, uuid, json, enum). Fields are NOT NULL unless `nullable = true`.\n\
- Groups are `[groups.<id>]` (nestable through `[groups.<id>.groups.<id>]`);\n\
  an Object joins a Group with `group = \"<id>\"`.\n\
- A split Project keeps one directory per Group, each with a `group.toml`.\n\
  Directory location is Group membership.\n\
- Keys starting with `x-` are yours and are left alone; other unknown keys\n\
  produce warnings.\n\
\n\
## Commands\n\
\n\
- `kpdb validate` checks the Project and reports Diagnostics with file and line.\n\
- `kpdb list` and `kpdb show <id>` read it.\n\
- `kpdb schema` prints the JSON Schema of the file format.\n\
- `kpdb migrate --check` shows pending format upgrades; `kpdb migrate` applies them.\n\
\n\
Edit the TOML directly and run `kpdb validate` afterwards. Keep comments and\n\
key order; they are part of the Project.\n",
        v = CURRENT_FORMAT_VERSION
    )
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
            format!("{} already exists; not overwriting", manifest.display()),
        ));
    }
    let io =
        |what: &str, e: std::io::Error| lifecycle_diag(codes::INIT_REFUSED, format!("{what}: {e}"));
    fs::create_dir_all(dir).map_err(|e| io("create Project folder", e))?;
    fs::write(&manifest, manifest_text(opts)).map_err(|e| io("write manifest", e))?;
    fs::write(dir.join(GUIDE_FILE), guide_text()).map_err(|e| io("write agent guide", e))?;
    Ok(InitReport {
        written: vec![MANIFEST_FILE.into(), GUIDE_FILE.into()],
    })
}

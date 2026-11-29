//! Payloads of connections, manifest sections, Plans and restore points
//! (#48). Generated to TypeScript like the rest (see
//! [`plan_typescript_files`]).

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::dto::DiagnosticDto;

/// `(file name, TypeScript source)` for every type here.
pub fn plan_typescript_files() -> Vec<(String, String)> {
    let cfg = ts_rs::Config::new();
    macro_rules! files {
        ($($t:ty),* $(,)?) => {
            vec![$((
                format!("{}.ts", <$t as TS>::name(&cfg)),
                <$t as TS>::export_to_string(&cfg).expect("exportable"),
            )),*]
        };
    }
    files![
        crate::connections::ConnectionDto,
        crate::connections::ConnectionInput,
        SourceInput,
        SourceDto,
        TargetDto,
        ManifestSections,
        PlanRequest,
        JobStatus,
        JobEvent,
        PlanView,
        PlanRow,
        ConflictDto,
        RenameDto,
        CodeRunWarning,
        PlanDecision,
        RenameChoice,
        ResolutionChoice,
        PlanSelection,
        ApplyResult,
        RestorePointDto,
    ]
}

/// What to plan. `kind` is `import` (`name` is a Source of the manifest) or
/// `sync` (`name` is the Target, `django` or `ef`).
#[derive(Debug, Clone, Deserialize, TS)]
pub struct PlanRequest {
    pub kind: String,
    pub name: String,
    /// Sync only: the code folder, relative to the Project (default: the
    /// manifest's only Source of that kind).
    pub path: Option<String>,
    /// Sync only: carry deletions over.
    pub allow_delete: bool,
    /// The opt-in paths that RUN PROJECT CODE: `sqlmigrate` (Django) or
    /// `ef_tools` (EF). Needs `confirmed_run_code`.
    pub run_code: Option<String>,
    /// The user saw the warning and explicitly accepted it.
    pub confirmed_run_code: bool,
    /// Django `sqlmigrate`: the interpreter (default `python3`).
    pub python: Option<String>,
    /// Live Sources: tables read per round.
    pub batch_size: Option<u32>,
}

/// `running`, `done`, `failed` or `cancelled`.
#[derive(Debug, Clone, Serialize, TS)]
pub struct JobStatus {
    pub job: u32,
    pub state: String,
    /// Objects read so far and in all (0 and 0 when the size is unknown).
    pub done: u32,
    pub total: u32,
    pub message: String,
    /// Set when `state` is `done`: the Plan to review.
    pub plan_id: Option<u32>,
    /// Set when `state` is `failed`.
    pub errors: Vec<DiagnosticDto>,
}

/// Emitted as the `plan-progress` event while a job runs.
#[derive(Debug, Clone, Serialize, TS)]
pub struct JobEvent {
    pub job: u32,
    pub state: String,
    pub done: u32,
    pub total: u32,
    pub message: String,
}

/// One line of a Plan's review list.
#[derive(Debug, Clone, Serialize, TS)]
pub struct PlanRow {
    /// Position in the Plan's change list (what `PlanSelection` refers to).
    pub index: u32,
    /// Whether the row can be left out of the apply (not code edits).
    pub selectable: bool,
    /// `project` or `code` (sync edits to the code).
    pub side: String,
    /// `add_group`, `add_object`, `update_object`, `remove_object`,
    /// `relink_object` or `code_edit`.
    pub change: String,
    pub id: String,
    /// `table`, `view`, ..., or `group`.
    pub object_kind: String,
    /// The Group the Object is in (`null`: the Project root).
    pub group: Option<String>,
    pub summary: String,
}

#[derive(Debug, Clone, Serialize, TS)]
pub struct ConflictDto {
    pub key: String,
    pub id: String,
    pub element: String,
    pub attr: Option<String>,
    pub base: Option<String>,
    pub project: Option<String>,
    /// The Source's (import) or the code's (sync) value.
    pub source: Option<String>,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, TS)]
pub struct RenameDto {
    pub id: String,
    pub from: String,
    pub to: String,
    pub to_schema: Option<String>,
    pub to_name: String,
    pub similarity: u32,
}

/// The warning to show before an opt-in path that runs project code.
#[derive(Debug, Clone, Serialize, TS)]
pub struct CodeRunWarning {
    pub kind: String,
    pub warning: String,
}

/// A Plan to review. Planning is a pure function of its inputs, so every
/// decision returns a fresh `PlanView`.
#[derive(Debug, Clone, Serialize, TS)]
pub struct PlanView {
    pub plan_id: u32,
    pub kind: String,
    pub name: String,
    pub dialect: String,
    pub rows: Vec<PlanRow>,
    /// Renames are asked first: they change which conflicts exist.
    pub renames: Vec<RenameDto>,
    pub conflicts: Vec<ConflictDto>,
    pub diagnostics: Vec<DiagnosticDto>,
    /// Whether rows can be left out (imports); a sync applies as a whole.
    pub partial_apply: bool,
    /// The Plan came from running project code.
    pub ran_project_code: bool,
}

#[derive(Debug, Clone, Deserialize, TS)]
pub struct RenameChoice {
    pub id: String,
    pub schema: Option<String>,
    pub name: String,
}

#[derive(Debug, Clone, Deserialize, TS)]
pub struct ResolutionChoice {
    pub key: String,
    /// `project`, or `source` (import) / `code` (sync).
    pub side: String,
}

/// Answers to what a Plan reported; each call adds to the earlier ones.
#[derive(Debug, Clone, Default, Deserialize, TS)]
pub struct PlanDecision {
    pub renames: Vec<RenameChoice>,
    pub resolutions: Vec<ResolutionChoice>,
}

/// Rows left out of the apply (`PlanRow::index`).
#[derive(Debug, Clone, Default, Deserialize, TS)]
pub struct PlanSelection {
    pub excluded: Vec<u32>,
}

#[derive(Debug, Clone, Serialize, TS)]
pub struct RestorePointDto {
    pub dir: String,
    pub files: Vec<String>,
    pub absent: Vec<String>,
    pub created_unix: u32,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, TS)]
pub struct ApplyResult {
    pub event: crate::ChangeEvent,
    pub written: Vec<String>,
    pub restore: RestorePointDto,
    /// Includes the advice to revert with git.
    pub message: String,
    pub diagnostics: Vec<DiagnosticDto>,
}

/// A `[sources.<name>]` section to write.
#[derive(Debug, Clone, Deserialize, TS)]
pub struct SourceInput {
    pub name: String,
    /// `ddl`, `database`, `django` or `ef`.
    pub kind: String,
    pub dialect: String,
    pub path: Option<String>,
    /// The name of a saved connection (never a URL).
    pub connection: Option<String>,
    pub include: Vec<String>,
    pub exclude: Vec<String>,
}

#[derive(Debug, Clone, Serialize, TS)]
pub struct SourceDto {
    pub name: String,
    pub kind: String,
    pub dialect: String,
    pub path: Option<String>,
    pub connection: Option<String>,
    pub include: Vec<String>,
    pub exclude: Vec<String>,
}

/// A `[targets.<name>]` section: its keys as TOML text.
#[derive(Debug, Clone, Serialize, TS)]
pub struct TargetDto {
    pub name: String,
    pub toml: String,
}

#[derive(Debug, Clone, Serialize, TS)]
pub struct ManifestSections {
    pub sources: Vec<SourceDto>,
    pub targets: Vec<TargetDto>,
}

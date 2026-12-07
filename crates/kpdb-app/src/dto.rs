//! The payloads that cross the IPC boundary. Rust is the single source: the
//! TypeScript types in `frontend/src/generated` are generated from these
//! (see `tests/generated_types.rs`). Numbers are `f64`/`u32` so they become
//! TypeScript `number`, not `bigint`.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// `(file name, TypeScript source)` for every payload type, one file each.
pub fn typescript_files() -> Vec<(String, String)> {
    let cfg = ts_rs::Config::new();
    macro_rules! files {
        ($($t:ty),* $(,)?) => {
            vec![$((
                format!("{}.ts", <$t as TS>::name(&cfg)),
                <$t as TS>::export_to_string(&cfg).expect("exportable"),
            )),*]
        };
    }
    let mut out = crate::dto_edit::edit_typescript_files();
    out.extend(crate::dto_plan::plan_typescript_files());
    out.extend(crate::dto_external::external_typescript_files());
    out.extend(files![
        ThemeName,
        GroupNode,
        ObjectHeader,
        Status,
        ProjectSummary,
        SkillSaved,
        SkillFileSaved,
        SceneNode,
        Scene,
        crate::canvas_dto::SceneUpdate,
        FieldRow,
        ObjectDetails,
        DiagnosticDto,
        ChangeEvent,
        CommandError,
        crate::canvas_dto::HiddenItem,
        crate::canvas_dto::SceneLink,
        crate::canvas_dto::LinkEnd,
        crate::canvas_dto::LinkDetails,
        crate::canvas_dto::TableFields,
        crate::drilldown_dto::Crumb,
        crate::drilldown_dto::DrillItem,
        crate::drilldown_dto::DrillDown,
        crate::drilldown_dto::ViewMode,
        TerminalInfo,
        TerminalOutput,
        TerminalExit,
        TerminalPreset,
        DiskChange,
        crate::arrange_ui::ArrangeRequest,
        crate::arrange_ui::ArrangeProgress,
        crate::arrange_ui::ArrangeOutcome,
    ]);
    out.extend(crate::gestures::gesture_typescript_files());
    out
}

/// Which palette the canvas colours are computed for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize, Serialize, TS)]
#[serde(rename_all = "lowercase")]
pub enum ThemeName {
    Light,
    Dark,
}

/// A Group and its sub-Groups (Objects are listed separately).
#[derive(Debug, Clone, Serialize, TS)]
pub struct GroupNode {
    pub id: String,
    pub display_name: String,
    pub children: Vec<GroupNode>,
}

/// What the Group tree needs to know about an Object: enough to list it,
/// not to edit it (details load on demand).
#[derive(Debug, Clone, Serialize, TS)]
pub struct ObjectHeader {
    pub id: String,
    /// `table`, `view`, `procedure`, `trigger`, `sequence` or `enum`.
    pub kind: String,
    pub group: Option<String>,
    pub db_name: String,
    pub display_name: String,
    /// Tables only.
    pub field_count: Option<u32>,
}

/// The small, always-current state of the Session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
pub struct Status {
    pub dirty: bool,
    pub can_undo: bool,
    pub can_redo: bool,
    pub errors: u32,
    pub warnings: u32,
}

/// What opening a Project sends: the Group tree and a header per Object.
#[derive(Debug, Clone, Serialize, TS)]
pub struct ProjectSummary {
    /// The Project folder.
    pub path: String,
    pub name: String,
    pub groups: Vec<GroupNode>,
    pub objects: Vec<ObjectHeader>,
    /// The Layout the canvas shows (`None`: automatic placement).
    pub layout: Option<String>,
    pub layouts: Vec<String>,
    pub status: Status,
}

/// One file of the Agent skill and what happened to it: `written`,
/// `updated` or `unchanged`.
#[derive(Debug, Clone, Serialize, TS)]
pub struct SkillFileSaved {
    pub path: String,
    pub outcome: String,
}

/// What "Save agent skill to Project..." returns: the files, and the block
/// of text to paste into the user's own instructions file.
#[derive(Debug, Clone, Serialize, TS)]
pub struct SkillSaved {
    pub skill_dir: String,
    pub files: Vec<SkillFileSaved>,
    pub instruction_block: String,
}

/// One drawable Group or Object, in canvas coordinates.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
pub struct SceneNode {
    pub id: String,
    /// `group` or an Object kind.
    pub kind: String,
    pub parent: Option<String>,
    pub label: String,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    /// The anchor in canvas coordinates. For a Group it can differ from the
    /// drawn top-left (ADR 0006); for other Objects it equals `x`, `y`.
    pub anchor_x: f64,
    pub anchor_y: f64,
    /// The anchor relative to the parent Group's anchor: the coordinates
    /// `move_node` takes, so a drag sends `rel + delta`.
    pub rel_x: f64,
    pub rel_y: f64,
    pub collapsed: bool,
    /// Groups: how many Tables sit anywhere inside (for the badge and tile).
    pub table_count: Option<u32>,
    /// Groups: direct sub-Groups.
    pub group_count: Option<u32>,
    /// Groups: every Object inside, of any kind.
    pub object_count: Option<u32>,
    /// Collapsed Groups: the names of the first few direct children, for the
    /// tile. Empty otherwise.
    pub preview: Vec<String>,
    /// `#rrggbb`, already mixed for the requested theme.
    pub fill: Option<String>,
    /// `#rrggbb`: the text colour to use on `fill` (black or white for the
    /// best contrast, or the one set by hand). `None`: use the theme's.
    pub text_color: Option<String>,
    /// Present (`true`) when `text_color` was set by hand in the Layout, not
    /// chosen for the fill.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub text_manual: Option<bool>,
}

/// Everything the canvas draws for one Layout and theme. A render cache the
/// frontend throws away on every change event, never a second model.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
pub struct Scene {
    pub layout: Option<String>,
    /// Visible nodes only, parents before their children.
    pub nodes: Vec<SceneNode>,
    /// The label colour for the theme, `#rrggbb`.
    pub label_color: String,
    /// Groups and Objects the Layout hides, for the unhide list.
    pub hidden: Vec<crate::canvas_dto::HiddenItem>,
    /// Relationships between drawn Objects (foreign keys, view
    /// dependencies, triggers). Links to anything not drawn are left out.
    pub links: Vec<crate::canvas_dto::SceneLink>,
}

#[derive(Debug, Clone, Serialize, TS)]
pub struct FieldRow {
    pub id: String,
    pub type_label: String,
    pub nullable: bool,
    pub identity: bool,
    pub primary_key: bool,
}

/// An Object's details, loaded when the user looks at it.
#[derive(Debug, Clone, Serialize, TS)]
pub struct ObjectDetails {
    pub header: ObjectHeader,
    pub comment: Option<String>,
    /// Tables only.
    pub fields: Vec<FieldRow>,
}

#[derive(Debug, Clone, Serialize, TS)]
pub struct DiagnosticDto {
    /// `error` or `warning`.
    pub severity: String,
    pub code: String,
    pub message: String,
    pub file: Option<String>,
    pub line: Option<u32>,
    pub id_path: Option<String>,
}

/// Sent to every window after the Project changed. The frontend re-reads
/// what it shows (scene, open details) and keeps no model of its own.
#[derive(Debug, Clone, Serialize, TS)]
pub struct ChangeEvent {
    /// Increases with every change; lets the frontend drop stale replies.
    pub revision: u32,
    /// Ids of the Objects or Groups whose content changed. Empty when
    /// `reset` is set.
    pub changed_ids: Vec<String>,
    /// Everything may have changed (undo, redo, reload): refetch it all.
    pub reset: bool,
    pub status: Status,
}

/// Why a command was refused; the Project is unchanged.
#[derive(Debug, Clone, Serialize, TS)]
pub struct CommandError {
    pub diagnostics: Vec<DiagnosticDto>,
}

/// A terminal tab that was started.
#[derive(Debug, Clone, Serialize, TS)]
pub struct TerminalInfo {
    pub id: u32,
    /// The program that runs in it.
    pub shell: String,
    /// Its working directory: the Project root.
    pub cwd: String,
}

/// Event `terminal-output`: text a terminal printed.
#[derive(Debug, Clone, Serialize, TS)]
pub struct TerminalOutput {
    pub id: u32,
    pub data: String,
}

/// Event `terminal-exit`: the shell of a terminal ended.
#[derive(Debug, Clone, Serialize, TS)]
pub struct TerminalExit {
    pub id: u32,
    pub code: Option<u32>,
}

/// A named command the user runs in a terminal tab. Saved in app settings,
/// never in the Project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct TerminalPreset {
    pub name: String,
    pub command: String,
}

/// Event `files-changed` (and the result of the disk-change handler): the
/// Project's files changed on disk outside the app.
#[derive(Debug, Clone, Serialize, TS)]
pub struct DiskChange {
    /// Files whose content on disk differs from what the app loaded.
    /// Empty: nothing relevant changed (our own save, an unrelated file).
    pub files: Vec<String>,
    /// The Project was re-read (it had no unsaved edits). When false and
    /// `files` is not empty, the user has unsaved edits and the disk
    /// version was not loaded.
    pub reloaded: bool,
    /// The `project-changed` payload for the reload, if one happened.
    pub event: Option<ChangeEvent>,
    /// Objects whose definition or Group differs after the load (added ones
    /// included): the "changed externally" list. Empty when nothing loaded.
    pub changed_ids: Vec<String>,
    /// Objects that existed before the load and are gone now.
    pub removed_ids: Vec<String>,
    /// Files waiting for a decision (see `resolve_conflicts`): every changed
    /// file while there are unsaved edits. Never loaded or overwritten
    /// before the user chooses.
    pub conflicts: Vec<String>,
    /// The subset of `conflicts` that also holds unsaved edits of ours.
    pub unsaved: Vec<String>,
    /// Why changed files could not be loaded (they do not parse into a
    /// model): the last good version stays on screen. Empty normally.
    pub load_errors: Vec<DiagnosticDto>,
}

//! The Tauri shell: forwards IPC calls to [`AppCore`] and broadcasts the
//! [`ChangeEvent`] each edit returns. No logic lives here (it is not unit
//! tested); the command layer behind it is.

use std::path::PathBuf;

use tauri::{AppHandle, Emitter, Manager, State};

use crate::arrange_ui::{ArrangeOutcome, ArrangeRequest};
use crate::canvas_dto::{LinkDetails, SceneUpdate, TableFields};
use crate::drilldown_dto::{DrillDown, ViewMode};
use crate::dto::*;
use crate::dto_edit::*;
use crate::dto_external::*;
use crate::gestures::NodeMove;
use crate::shell_plans;
use crate::terminal::TerminalEvent;
use crate::watcher::WatchEvent;
use crate::AppCore;

/// The event every window listens to: payload is a [`ChangeEvent`].
pub const PROJECT_CHANGED: &str = "project-changed";
/// Sent after a Project was opened or closed: payload is `ProjectSummary | null`.
pub const PROJECT_OPENED: &str = "project-opened";

/// Text a terminal printed: payload is [`TerminalOutput`].
pub const TERMINAL_OUTPUT: &str = "terminal-output";
/// A terminal's shell ended: payload is [`TerminalExit`].
pub const TERMINAL_EXIT: &str = "terminal-exit";
/// Project files changed on disk outside the app: payload is [`DiskChange`].
pub const FILES_CHANGED: &str = "files-changed";

/// The file watcher can no longer be trusted: payload is [`WatchDegraded`].
pub const WATCH_DEGRADED: &str = "watch-degraded";

/// How often unsaved edits are snapshotted for crash recovery.
const RECOVERY_INTERVAL: std::time::Duration = std::time::Duration::from_secs(5);

type Reply<T> = Result<T, CommandError>;

fn broadcast(app: &AppHandle, ev: Reply<ChangeEvent>) -> Reply<ChangeEvent> {
    if let Ok(e) = &ev {
        let _ = app.emit(PROJECT_CHANGED, e);
    }
    ev
}

#[tauri::command(async)]
fn open_project(app: AppHandle, core: State<AppCore>, path: String) -> Reply<ProjectSummary> {
    let s = core.open_project(&PathBuf::from(path))?;
    let _ = app.emit(PROJECT_OPENED, &s);
    watch(&app, &core);
    Ok(s)
}

#[tauri::command(async)]
fn new_project(
    app: AppHandle,
    core: State<AppCore>,
    path: String,
    name: Option<String>,
) -> Reply<ProjectSummary> {
    let s = core.new_project(&PathBuf::from(path), name.as_deref())?;
    let _ = app.emit(PROJECT_OPENED, &s);
    watch(&app, &core);
    Ok(s)
}

/// Where the folder picker of "Save agent skill to Project..." starts.
#[tauri::command]
fn skill_default_destination(core: State<AppCore>) -> Reply<String> {
    core.skill_default_destination()
}

/// Save the Agent skill into `destination` (default: the repository's skills folder).
#[tauri::command(async)]
fn save_skill(core: State<AppCore>, destination: Option<String>) -> Reply<SkillSaved> {
    core.save_skill(destination.as_deref().map(std::path::Path::new))
}

/// Watch the Project folder; each batch of changes goes through the
/// disk-change handler and is announced as `files-changed`, plus
/// `project-changed` when the Project was reloaded. A watcher that cannot
/// start is not fatal (the app works, edits just need a manual reload).
fn watch(app: &AppHandle, core: &State<AppCore>) {
    let app = app.clone();
    let sink = std::sync::Arc::new(move |ev: WatchEvent| {
        let core = app.state::<AppCore>();
        let outcome = core.handle_watch_event(ev);
        if let Some(d) = &outcome.degraded {
            let _ = app.emit(WATCH_DEGRADED, d);
        }
        if let Some(change) = &outcome.change {
            announce(&app, change);
        }
    });
    if let Err(e) = core.watch_project(sink) {
        eprintln!("{}", e.diagnostics[0].message);
    }
}

/// Tell every window about a disk change: the reload (if any) as
/// `project-changed`, and the change itself as `files-changed`.
fn announce(app: &AppHandle, change: &DiskChange) {
    if let Some(e) = &change.event {
        let _ = app.emit(PROJECT_CHANGED, e);
    }
    let _ = app.emit(FILES_CHANGED, change);
}

#[tauri::command(async)]
fn resolve_conflicts(
    app: AppHandle,
    core: State<AppCore>,
    resolutions: Vec<FileResolution>,
) -> Reply<DiskChange> {
    let change = core.resolve_conflicts(&resolutions)?;
    announce(&app, &change);
    Ok(change)
}

/// Check the disk now: the fallback when the watcher is degraded.
#[tauri::command(async)]
fn check_disk(app: AppHandle, core: State<AppCore>) -> Reply<DiskChange> {
    let change = core.check_disk()?;
    if !change.files.is_empty() {
        announce(&app, &change);
    }
    Ok(change)
}

#[tauri::command(async)]
fn pending_recovery(core: State<AppCore>) -> Reply<Option<RecoveryOffer>> {
    core.pending_recovery()
}

#[tauri::command(async)]
fn restore_recovery(app: AppHandle, core: State<AppCore>) -> Reply<RecoveryResult> {
    let r = core.restore_recovery()?;
    let _ = app.emit(PROJECT_CHANGED, &r.event);
    Ok(r)
}

#[tauri::command(async)]
fn discard_recovery(core: State<AppCore>) -> Reply<()> {
    core.discard_recovery()
}

/// The Project path given on the command line, if any.
#[tauri::command]
fn startup_path() -> Option<String> {
    std::env::args().nth(1)
}

#[tauri::command(async)]
fn summary(core: State<AppCore>) -> Reply<ProjectSummary> {
    core.summary()
}

#[tauri::command(async)]
fn scene(core: State<AppCore>, theme: ThemeName) -> Reply<Scene> {
    core.scene(theme)
}

/// The scene as an update to the one the frontend holds: see `scene_delta.rs`.
#[tauri::command(async)]
fn scene_update(core: State<AppCore>, theme: ThemeName, have: Option<u32>) -> Reply<SceneUpdate> {
    core.scene_update(theme, have)
}

#[tauri::command(async)]
fn object_details(core: State<AppCore>, id: String) -> Reply<ObjectDetails> {
    core.object_details(&id)
}

#[tauri::command(async)]
fn diagnostics(core: State<AppCore>) -> Reply<Vec<DiagnosticDto>> {
    core.diagnostics()
}

#[tauri::command(async)]
fn move_node(
    app: AppHandle,
    core: State<AppCore>,
    id: String,
    x: f64,
    y: f64,
    drag: bool,
) -> Reply<ChangeEvent> {
    broadcast(
        &app,
        core.move_node(&id, x.round() as i64, y.round() as i64, drag),
    )
}

#[tauri::command(async)]
fn set_collapsed(
    app: AppHandle,
    core: State<AppCore>,
    id: String,
    collapsed: bool,
) -> Reply<ChangeEvent> {
    broadcast(&app, core.set_collapsed(&id, collapsed))
}

#[tauri::command(async)]
fn set_hidden(
    app: AppHandle,
    core: State<AppCore>,
    ids: Vec<String>,
    hidden: bool,
) -> Reply<ChangeEvent> {
    let ids: Vec<&str> = ids.iter().map(String::as_str).collect();
    broadcast(&app, core.set_hidden(&ids, hidden))
}

#[tauri::command(async)]
fn end_drag(core: State<AppCore>) -> Reply<()> {
    core.end_drag()
}

#[tauri::command(async)]
fn drill_down(core: State<AppCore>, group: Option<String>) -> Reply<DrillDown> {
    core.drill_down(group.as_deref())
}

#[tauri::command(async)]
fn view_mode(core: State<AppCore>) -> Reply<ViewMode> {
    core.view_mode()
}

#[tauri::command(async)]
fn set_view_mode(core: State<AppCore>, mode: ViewMode) -> Reply<()> {
    core.set_view_mode(mode)
}

#[tauri::command(async)]
fn table_fields(core: State<AppCore>, ids: Vec<String>) -> Reply<Vec<TableFields>> {
    core.table_fields(&ids)
}

#[tauri::command(async)]
fn link_details(
    core: State<AppCore>,
    from: String,
    to: String,
    kind: String,
    name: String,
) -> Reply<LinkDetails> {
    core.link_details(&from, &to, &kind, &name)
}

#[tauri::command(async)]
fn undo(app: AppHandle, core: State<AppCore>) -> Reply<ChangeEvent> {
    broadcast(&app, core.undo())
}

#[tauri::command(async)]
fn redo(app: AppHandle, core: State<AppCore>) -> Reply<ChangeEvent> {
    broadcast(&app, core.redo())
}

#[tauri::command(async)]
fn save(app: AppHandle, core: State<AppCore>) -> Reply<ChangeEvent> {
    broadcast(&app, core.save())
}

#[tauri::command(async)]
fn export_dbml(core: State<AppCore>, path: String) -> Reply<()> {
    core.export_dbml(std::path::Path::new(&path))
}

#[tauri::command(async)]
fn storage(core: State<AppCore>) -> Reply<String> {
    core.storage()
}

#[tauri::command(async)]
fn set_storage(app: AppHandle, core: State<AppCore>, to: String) -> Reply<ChangeEvent> {
    broadcast(&app, core.set_storage(&to))
}

#[tauri::command(async)]
fn reload(app: AppHandle, core: State<AppCore>) -> Reply<ChangeEvent> {
    broadcast(&app, core.reload())
}

#[tauri::command(async)]
fn edit(app: AppHandle, core: State<AppCore>, request: EditRequest) -> Reply<ChangeEvent> {
    broadcast(&app, core.edit(request))
}

#[tauri::command(async)]
fn inspector(core: State<AppCore>, id: String) -> Reply<Inspector> {
    core.inspector(&id)
}

#[tauri::command(async)]
fn impact(core: State<AppCore>, id: String) -> Reply<Impact> {
    core.impact(&id)
}

// ---- canvas editing gestures (#35) ------------------------------------------

#[tauri::command(async)]
fn move_nodes(
    app: AppHandle,
    core: State<AppCore>,
    moves: Vec<NodeMove>,
    drag: bool,
) -> Reply<ChangeEvent> {
    broadcast(&app, core.move_nodes(&moves, drag))
}

#[tauri::command(async)]
fn drop_into_group(
    app: AppHandle,
    core: State<AppCore>,
    moves: Vec<NodeMove>,
    to: Option<String>,
) -> Reply<ChangeEvent> {
    broadcast(&app, core.drop_into_group(&moves, to.as_deref()))
}

#[tauri::command(async)]
fn add_table_at(
    app: AppHandle,
    core: State<AppCore>,
    group: Option<String>,
    x: f64,
    y: f64,
) -> Reply<ChangeEvent> {
    broadcast(
        &app,
        core.add_table_at(group.as_deref(), x.round() as i64, y.round() as i64),
    )
}

#[tauri::command(async)]
fn add_group_at(
    app: AppHandle,
    core: State<AppCore>,
    id: Option<String>,
    parent: Option<String>,
    x: f64,
    y: f64,
) -> Reply<ChangeEvent> {
    broadcast(
        &app,
        core.add_group_at(
            id.as_deref(),
            parent.as_deref(),
            x.round() as i64,
            y.round() as i64,
        ),
    )
}

#[tauri::command(async)]
fn set_collapsed_many(
    app: AppHandle,
    core: State<AppCore>,
    ids: Vec<String>,
    collapsed: bool,
) -> Reply<ChangeEvent> {
    broadcast(&app, core.set_collapsed_many(&ids, collapsed))
}

#[tauri::command(async)]
fn impact_many(core: State<AppCore>, ids: Vec<String>) -> Reply<Impact> {
    core.impact_many(&ids)
}

#[tauri::command(async)]
fn changed_on_disk(core: State<AppCore>) -> Reply<Vec<String>> {
    core.changed_on_disk()
}

/// Only after the user confirmed overwriting files changed on disk.
#[tauri::command(async)]
fn save_overwriting(app: AppHandle, core: State<AppCore>) -> Reply<ChangeEvent> {
    broadcast(&app, core.save_overwriting())
}

#[tauri::command(async)]
fn get_setting(core: State<AppCore>, key: String) -> Option<serde_json::Value> {
    core.get_setting(&key)
}

#[tauri::command(async)]
fn set_setting(core: State<AppCore>, key: String, value: serde_json::Value) -> Reply<()> {
    core.set_setting(&key, value)
}

#[tauri::command(async)]
fn open_terminal(
    app: AppHandle,
    core: State<AppCore>,
    rows: u16,
    cols: u16,
) -> Reply<TerminalInfo> {
    core.open_terminal(
        rows,
        cols,
        std::sync::Arc::new(move |ev| match ev {
            TerminalEvent::Output { id, data } => {
                let _ = app.emit(TERMINAL_OUTPUT, TerminalOutput { id, data });
            }
            TerminalEvent::Exit { id, code } => {
                let _ = app.emit(TERMINAL_EXIT, TerminalExit { id, code });
            }
        }),
    )
}

#[tauri::command(async)]
fn terminal_write(core: State<AppCore>, id: u32, data: String) -> Reply<()> {
    core.terminal_write(id, &data)
}

#[tauri::command(async)]
fn terminal_resize(core: State<AppCore>, id: u32, rows: u16, cols: u16) -> Reply<()> {
    core.terminal_resize(id, rows, cols)
}

#[tauri::command(async)]
fn terminal_close(core: State<AppCore>, id: u32) {
    core.terminal_close(id);
}

#[tauri::command(async)]
fn terminal_presets(core: State<AppCore>) -> Reply<Vec<TerminalPreset>> {
    core.terminal_presets()
}

#[tauri::command(async)]
fn save_terminal_preset(core: State<AppCore>, preset: TerminalPreset) -> Reply<()> {
    core.save_terminal_preset(preset)
}

#[tauri::command(async)]
fn delete_terminal_preset(core: State<AppCore>, name: String) -> Reply<()> {
    core.delete_terminal_preset(&name)
}

/// Event `arrange-progress`: payload is [`ArrangeProgress`].
pub const ARRANGE_PROGRESS: &str = "arrange-progress";

/// Runs on the async command pool, never the UI thread, and holds the
/// Session lock only while planning and applying (see `arrange_ui.rs`).
#[tauri::command(async)]
fn arrange(app: AppHandle, core: State<AppCore>, request: ArrangeRequest) -> Reply<ArrangeOutcome> {
    let out = core.arrange(&request, &|p| {
        let _ = app.emit(ARRANGE_PROGRESS, p);
    })?;
    if let Some(e) = &out.event {
        let _ = app.emit(PROJECT_CHANGED, e);
    }
    Ok(out)
}

#[tauri::command(async)]
fn cancel_arrange(core: State<AppCore>) {
    core.cancel_arrange();
}

/// Smoke test hook: with `KPDB_SMOKE` set, the frontend reports what it drew
/// once a Project is on screen, and the app prints it and exits. Proves the
/// webview, IPC and rendering work together without needing a display capture.
#[tauri::command]
fn smoke_report(drawn_nodes: u32, theme: String) {
    if std::env::var_os("KPDB_SMOKE").is_some_and(|v| v != "perf") {
        println!("KPDB_SMOKE drawn_nodes={drawn_nodes} theme={theme}");
        std::process::exit(0);
    }
}

/// `KPDB_SMOKE=perf`: the frontend runs its canvas measurements in the real
/// webview, prints them through [`smoke_text`] and the app exits.
#[tauri::command]
fn smoke_mode() -> Option<String> {
    std::env::var("KPDB_SMOKE").ok()
}

#[tauri::command]
fn smoke_text(text: String) {
    println!("{text}");
    std::process::exit(0);
}

pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(AppCore::new())
        .invoke_handler(tauri::generate_handler![
            open_project,
            new_project,
            skill_default_destination,
            save_skill,
            startup_path,
            summary,
            scene,
            scene_update,
            object_details,
            diagnostics,
            move_node,
            set_collapsed,
            set_hidden,
            table_fields,
            link_details,
            end_drag,
            drill_down,
            view_mode,
            set_view_mode,
            undo,
            redo,
            save,
            storage,
            export_dbml,
            set_storage,
            reload,
            edit,
            inspector,
            impact,
            move_nodes,
            drop_into_group,
            add_table_at,
            add_group_at,
            set_collapsed_many,
            impact_many,
            changed_on_disk,
            save_overwriting,
            get_setting,
            set_setting,
            smoke_report,
            smoke_mode,
            smoke_text,
            open_terminal,
            terminal_write,
            terminal_resize,
            terminal_close,
            terminal_presets,
            save_terminal_preset,
            delete_terminal_preset,
            shell_plans::connections_list,
            shell_plans::connection_save,
            shell_plans::connection_delete,
            shell_plans::manifest_sections,
            shell_plans::set_source,
            shell_plans::remove_source,
            shell_plans::set_target,
            shell_plans::remove_target,
            shell_plans::run_code_warning,
            shell_plans::plan_start,
            shell_plans::job_status,
            shell_plans::job_cancel,
            shell_plans::plan_view,
            shell_plans::plan_decide,
            shell_plans::plan_apply,
            shell_plans::restore_points,
            resolve_conflicts,
            check_disk,
            pending_recovery,
            restore_recovery,
            discard_recovery,
            arrange,
            cancel_arrange,
        ])
        .setup(|app| {
            // Periodic recovery snapshots of unsaved edits (see recovery.rs).
            let handle = app.handle().clone();
            std::thread::spawn(move || loop {
                std::thread::sleep(RECOVERY_INTERVAL);
                let _ = handle.state::<AppCore>().write_recovery_snapshot();
            });
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("error while building the KpDbPlanner app")
        .run(|app, event| {
            // A clean exit leaves no snapshot; one left behind means a crash.
            if let tauri::RunEvent::Exit = event {
                let _ = app.state::<AppCore>().discard_recovery();
            }
        });
}

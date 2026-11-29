//! The Tauri shell: forwards IPC calls to [`AppCore`] and broadcasts the
//! [`ChangeEvent`] each edit returns. No logic lives here (it is not unit
//! tested); the command layer behind it is.

use std::path::PathBuf;

use tauri::{AppHandle, Emitter, Manager, State};

use crate::dto::*;
use crate::dto_edit::*;
use crate::AppCore;

/// The event every window listens to: payload is a [`ChangeEvent`].
pub const PROJECT_CHANGED: &str = "project-changed";
/// Sent after a Project was opened or closed: payload is `ProjectSummary | null`.
pub const PROJECT_OPENED: &str = "project-opened";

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
    Ok(s)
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

/// Smoke test hook: with `KPDB_SMOKE` set, the frontend reports what it drew
/// once a Project is on screen, and the app prints it and exits. Proves the
/// webview, IPC and rendering work together without needing a display capture.
#[tauri::command]
fn smoke_report(drawn_nodes: u32, theme: String) {
    if std::env::var_os("KPDB_SMOKE").is_some() {
        println!("KPDB_SMOKE drawn_nodes={drawn_nodes} theme={theme}");
        std::process::exit(0);
    }
}

pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(AppCore::new())
        .setup(|app| {
            // App settings live in the per-user config dir, never in a Project.
            if let Ok(dir) = app.path().app_config_dir() {
                app.state::<AppCore>()
                    .attach_settings(&dir.join("settings.json"));
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            open_project,
            startup_path,
            summary,
            scene,
            object_details,
            diagnostics,
            move_node,
            set_collapsed,
            undo,
            redo,
            save,
            reload,
            edit,
            inspector,
            impact,
            changed_on_disk,
            save_overwriting,
            get_setting,
            set_setting,
            smoke_report,
        ])
        .run(tauri::generate_context!())
        .expect("error while running the KpDbPlanner app");
}

//! The Tauri shell: forwards IPC calls to [`AppCore`] and broadcasts the
//! [`ChangeEvent`] each edit returns. No logic lives here (it is not unit
//! tested); the command layer behind it is.

use std::path::PathBuf;

use tauri::{AppHandle, Emitter, State};

use crate::canvas_dto::TableFields;
use crate::dto::*;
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
fn table_fields(core: State<AppCore>, ids: Vec<String>) -> Reply<Vec<TableFields>> {
    core.table_fields(&ids)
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
            startup_path,
            summary,
            scene,
            object_details,
            diagnostics,
            move_node,
            set_collapsed,
            set_hidden,
            table_fields,
            end_drag,
            undo,
            redo,
            save,
            reload,
            smoke_report,
            smoke_mode,
            smoke_text,
        ])
        .run(tauri::generate_context!())
        .expect("error while running the KpDbPlanner app");
}

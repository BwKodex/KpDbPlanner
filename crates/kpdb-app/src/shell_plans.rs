//! Tauri forwarders for connections, manifest sections, Plans and restore
//! points (#48). No logic: each handler calls the [`AppCore`] method of the
//! same name. Kept apart from `shell.rs` so parallel tickets do not collide.

use tauri::{AppHandle, Emitter, Manager, State};

use crate::connections::{ConnectionDto, ConnectionInput};
use crate::dto::*;
use crate::dto_plan::*;
use crate::shell::PROJECT_CHANGED;
use crate::AppCore;

/// Progress of a running import or sync: payload is [`JobEvent`].
pub const PLAN_PROGRESS: &str = "plan-progress";

type Reply<T> = Result<T, CommandError>;

fn broadcast(app: &AppHandle, ev: Reply<ChangeEvent>) -> Reply<ChangeEvent> {
    if let Ok(e) = &ev {
        let _ = app.emit(PROJECT_CHANGED, e);
    }
    ev
}

#[tauri::command(async)]
pub fn connections_list(core: State<AppCore>) -> Vec<ConnectionDto> {
    core.connections().list()
}

#[tauri::command(async)]
pub fn connection_save(core: State<AppCore>, input: ConnectionInput) -> Reply<ConnectionDto> {
    core.connections().save(input)
}

#[tauri::command(async)]
pub fn connection_delete(core: State<AppCore>, name: String) -> Reply<()> {
    core.connections().delete(&name)
}

#[tauri::command(async)]
pub fn manifest_sections(core: State<AppCore>) -> Reply<ManifestSections> {
    core.manifest_sections()
}

#[tauri::command(async)]
pub fn set_source(app: AppHandle, core: State<AppCore>, source: SourceInput) -> Reply<ChangeEvent> {
    broadcast(&app, core.set_source(source))
}

#[tauri::command(async)]
pub fn remove_source(app: AppHandle, core: State<AppCore>, name: String) -> Reply<ChangeEvent> {
    broadcast(&app, core.remove_source(&name))
}

#[tauri::command(async)]
pub fn set_target(
    app: AppHandle,
    core: State<AppCore>,
    name: String,
    toml: String,
) -> Reply<ChangeEvent> {
    broadcast(&app, core.set_target(&name, &toml))
}

#[tauri::command(async)]
pub fn remove_target(app: AppHandle, core: State<AppCore>, name: String) -> Reply<ChangeEvent> {
    broadcast(&app, core.remove_target(&name))
}

#[tauri::command(async)]
pub fn run_code_warning(core: State<AppCore>, kind: String) -> Reply<CodeRunWarning> {
    core.run_code_warning(&kind)
}

/// Register the job, then run it on its own thread; progress and the end
/// arrive as `plan-progress` events.
#[tauri::command(async)]
pub fn plan_start(app: AppHandle, core: State<AppCore>, request: PlanRequest) -> Reply<u32> {
    let job = core.plan_prepare(request)?;
    std::thread::spawn(move || {
        let core = app.state::<AppCore>();
        let sink_app = app.clone();
        core.plan_run(job, &move |ev| {
            let _ = sink_app.emit(PLAN_PROGRESS, ev);
        });
    });
    Ok(job)
}

#[tauri::command(async)]
pub fn job_status(core: State<AppCore>, job: u32) -> Reply<JobStatus> {
    core.job_status(job)
}

#[tauri::command(async)]
pub fn job_cancel(core: State<AppCore>, job: u32) -> Reply<()> {
    core.job_cancel(job)
}

#[tauri::command(async)]
pub fn plan_view(core: State<AppCore>) -> Reply<PlanView> {
    core.plan_view()
}

#[tauri::command(async)]
pub fn plan_decide(core: State<AppCore>, decision: PlanDecision) -> Reply<PlanView> {
    core.plan_decide(decision)
}

#[tauri::command(async)]
pub fn plan_apply(
    app: AppHandle,
    core: State<AppCore>,
    selection: PlanSelection,
) -> Reply<ApplyResult> {
    let done = core.plan_apply(selection)?;
    let _ = app.emit(PROJECT_CHANGED, &done.event);
    Ok(done)
}

#[tauri::command(async)]
pub fn restore_points(core: State<AppCore>) -> Reply<Vec<RestorePointDto>> {
    core.restore_points()
}

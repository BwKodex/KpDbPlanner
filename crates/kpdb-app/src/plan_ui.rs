//! Import and sync in the app (#48): the commands behind the review panel.
//!
//! # The flow
//!
//! 1. `plan_prepare(PlanRequest)` registers a job and checks the request
//!    (an opt-in path that runs project code needs the user's explicit
//!    confirmation, `KP1610`). `plan_run(job)` then runs it to completion
//!    on the calling thread (the shell spawns a thread for it): a live
//!    Source is read with progress and a cancel flag, with the Project
//!    unlocked; then the Plan is computed. A job ends `done`, `failed` or
//!    `cancelled`; none of them writes anything. `job_cancel` sets the flag.
//! 2. `plan_view` returns the Plan to review: a row per change (filter and
//!    bulk-accept are done by the panel over these rows), the rename
//!    suggestions, the conflicts and the report.
//! 3. `plan_decide` adds answers (accepted renames, conflict resolutions)
//!    and plans again: planning is a pure function of its inputs, so the
//!    stored Source read (for a live Source) or the files are simply
//!    planned once more. Renames first, because they change which
//!    conflicts exist.
//! 4. `plan_apply(selection)` leaves the excluded rows out (imports only),
//!    makes a restore point (see `restore`), applies the Plan as ONE
//!    undoable step and saves. It refuses over unsaved work (`KP1601`) so
//!    the restore point is exactly the state on disk.
//!
//! A sync applies as a whole: the engines build the code edits and the
//! new Baseline from one merge, so rows cannot be left out; conflicts are
//! still settled one by one.
//!
//! Codes (KP1600-KP1619): `KP1600` unknown job, `KP1601` unsaved changes
//! block applying, `KP1602` no Plan to act on, `KP1603` the restore point
//! could not be made (nothing was applied), `KP1604` the request is not
//! understood, `KP1610` project code would run without confirmation,
//! `KP1611` that opt-in path does not fit the Source, `KP1612` rows cannot
//! be left out of a sync, `KP1613` unknown side in a resolution.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, RwLock};

use kpdb_core::baseline::Baseline;
use kpdb_core::command::Session;
use kpdb_core::import::model::QualName;
use kpdb_core::import::ReadResult;
use kpdb_core::merge::Resolution;
use kpdb_core::plan::{Change, Decisions, Plan};
use kpdb_core::sync::{Preferences, Side};
use kpdb_core::tool::ToolError;
use kpdb_core::Diagnostic;
use kpdb_ef::tools::ToolRunner;
use kpdb_introspect::{CancelToken, Control, IntrospectError, Progress};

use crate::connections::{Connections, KeychainSecrets, SecretStore};
use crate::core::{dto, error};
use crate::dto::*;
use crate::dto_plan::*;
use crate::AppCore;

pub const NO_JOB: &str = "KP1600";
pub const UNSAVED: &str = "KP1601";
pub const NO_PLAN: &str = "KP1602";
pub const RESTORE_FAILED: &str = "KP1603";
pub const BAD_REQUEST: &str = "KP1604";
pub const RUN_CODE_UNCONFIRMED: &str = "KP1610";
pub const RUN_CODE_MISMATCH: &str = "KP1611";
pub const NO_PARTIAL_SYNC: &str = "KP1612";
pub const BAD_SIDE: &str = "KP1613";

/// The keychain service name entries are stored under.
pub const KEYCHAIN_SERVICE: &str = "KpDbPlanner";

type Runner = Arc<dyn ToolRunner + Send + Sync>;

// A panic on one worker must not turn every later command into a panic: the
// guarded state (settings handles, job tables) stays consistent between
// statements, so a poisoned lock is taken over instead of unwrapped.
fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn read<T>(l: &RwLock<T>) -> std::sync::RwLockReadGuard<'_, T> {
    l.read().unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn write<T>(l: &RwLock<T>) -> std::sync::RwLockWriteGuard<'_, T> {
    l.write().unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[cfg(test)]
mod poison_tests {
    use super::*;

    #[test]
    fn a_poisoned_lock_is_recovered_not_a_panic() {
        let l = Arc::new(RwLock::new(1));
        let m = Arc::new(Mutex::new(1));
        let (l2, m2) = (l.clone(), m.clone());
        let _ = std::thread::spawn(move || {
            let _a = l2.write().unwrap();
            let _b = m2.lock().unwrap();
            panic!("poison both");
        })
        .join();
        assert!(l.is_poisoned() && m.is_poisoned());
        *write(&l) = 2;
        assert_eq!(*read(&l), 2);
        *lock(&m) = 3;
        assert_eq!(*lock(&m), 3);
    }
}

/// State owned by this feature, held inside [`AppCore`].
pub struct PlanHost {
    secrets: RwLock<Arc<dyn SecretStore>>,
    data_dir: RwLock<Option<PathBuf>>,
    runner: RwLock<Runner>,
    jobs: Mutex<HashMap<u32, Arc<Job>>>,
    next_job: AtomicU32,
    next_plan: AtomicU32,
    current: Mutex<Option<StoredPlan>>,
}

impl PlanHost {
    pub(crate) fn new() -> PlanHost {
        PlanHost {
            secrets: RwLock::new(Arc::new(KeychainSecrets::new(KEYCHAIN_SERVICE))),
            data_dir: RwLock::new(None),
            runner: RwLock::new(Arc::new(kpdb_ef::tools::DotnetEf)),
            jobs: Mutex::new(HashMap::new()),
            next_job: AtomicU32::new(1),
            next_plan: AtomicU32::new(1),
            current: Mutex::new(None),
        }
    }
}

struct Job {
    cancel: CancelToken,
    request: PlanRequest,
    inner: Mutex<JobInner>,
}

struct JobInner {
    state: &'static str,
    done: u32,
    total: u32,
    message: String,
    plan_id: Option<u32>,
    errors: Vec<DiagnosticDto>,
}

enum Planned {
    Import(Box<Plan>),
    Django(Box<kpdb_sync_django::sync::SyncPlan>),
    Ef(Box<kpdb_ef::sync::SyncPlan>),
}

struct StoredPlan {
    id: u32,
    request: PlanRequest,
    decisions: Decisions,
    prefs: Preferences,
    /// A live Source's catalog, kept so deciding plans again without
    /// connecting again.
    read: Option<ReadResult>,
    /// Remembers the EF tools' script: re-planning must not run it again.
    runner: Arc<CachedRunner>,
    planned: Planned,
}

/// Runs the project's tools once per Plan, however often it is re-planned.
struct CachedRunner {
    inner: Runner,
    cache: Mutex<Option<Result<String, ToolError>>>,
}

impl ToolRunner for CachedRunner {
    fn script(
        &self,
        project_dir: &std::path::Path,
        source_dir: &std::path::Path,
    ) -> Result<String, ToolError> {
        let mut cache = lock(&self.cache);
        cache
            .get_or_insert_with(|| self.inner.script(project_dir, source_dir))
            .clone()
    }
}

fn cmd_err(diags: &[Diagnostic]) -> CommandError {
    CommandError {
        diagnostics: diags.iter().map(dto).collect(),
    }
}

fn warning_text(kind: &str) -> Option<&'static str> {
    match kind {
        "sqlmigrate" => Some(kpdb_sync_django::SQLMIGRATE_WARNING),
        "ef_tools" => Some(kpdb_ef::tools::WARNING),
        _ => None,
    }
}

impl AppCore {
    /// Replace the secret store (tests use an in-memory one).
    pub fn set_secret_store(&self, store: Arc<dyn SecretStore>) {
        *write(&self.plans.secrets) = store;
    }

    /// The connection manager over the app settings and the keychain.
    pub fn connections(&self) -> Connections {
        Connections::new(
            self.extras.settings.clone(),
            read(&self.plans.secrets).clone(),
        )
    }

    /// Where restore points are kept (default: next to the app settings).
    pub fn set_data_dir(&self, dir: &std::path::Path) {
        *write(&self.plans.data_dir) = Some(dir.to_path_buf());
    }

    fn data_dir(&self) -> PathBuf {
        read(&self.plans.data_dir)
            .clone()
            .or_else(|| crate::settings::default_path().and_then(|p| p.parent().map(PathBuf::from)))
            .unwrap_or_else(|| std::env::temp_dir().join("kpdb-app-data"))
    }

    /// Replace how the EF tools are run (tests use a fake).
    pub fn set_tool_runner(&self, runner: Arc<dyn ToolRunner + Send + Sync>) {
        *write(&self.plans.runner) = runner;
    }

    /// The warning to show before an opt-in path that runs project code.
    pub fn run_code_warning(&self, kind: &str) -> Result<CodeRunWarning, CommandError> {
        match warning_text(kind) {
            Some(w) => Ok(CodeRunWarning {
                kind: kind.into(),
                warning: w.into(),
            }),
            None => Err(error(BAD_REQUEST, &format!("unknown opt-in path `{kind}`"))),
        }
    }

    /// The restore points made for the open Project, newest first.
    pub fn restore_points(&self) -> Result<Vec<RestorePointDto>, CommandError> {
        let dir = self.with(|s| s.dir().to_path_buf())?;
        Ok(crate::restore::list(&self.data_dir(), &dir)
            .iter()
            .map(restore_dto)
            .collect())
    }

    // ---- jobs ------------------------------------------------------------

    /// Check `request` and register a job for it. Nothing runs yet.
    pub fn plan_prepare(&self, request: PlanRequest) -> Result<u32, CommandError> {
        self.with(|s| check_request(s, &request))??;
        let id = self.plans.next_job.fetch_add(1, Ordering::SeqCst);
        let job = Arc::new(Job {
            cancel: CancelToken::new(),
            request,
            inner: Mutex::new(JobInner {
                state: "running",
                done: 0,
                total: 0,
                message: "starting".into(),
                plan_id: None,
                errors: Vec::new(),
            }),
        });
        lock(&self.plans.jobs).insert(id, job);
        Ok(id)
    }

    fn job(&self, id: u32) -> Result<Arc<Job>, CommandError> {
        lock(&self.plans.jobs)
            .get(&id)
            .cloned()
            .ok_or_else(|| error(NO_JOB, &format!("no job {id}")))
    }

    pub fn job_status(&self, id: u32) -> Result<JobStatus, CommandError> {
        Ok(status_of(id, &*self.job(id)?))
    }

    /// Ask a running job to stop. Cancelling changes nothing: a job only
    /// ever reads and plans.
    pub fn job_cancel(&self, id: u32) -> Result<(), CommandError> {
        self.job(id)?.cancel.cancel();
        Ok(())
    }

    /// Run a prepared job to its end on this thread; `sink` hears every
    /// progress step and the end.
    pub fn plan_run(&self, id: u32, sink: &dyn Fn(JobEvent)) -> JobStatus {
        let Ok(job) = self.job(id) else {
            return JobStatus {
                job: id,
                state: "failed".into(),
                done: 0,
                total: 0,
                message: "unknown job".into(),
                plan_id: None,
                errors: vec![],
            };
        };
        let emit = |job: &Job| {
            let s = status_of(id, job);
            sink(JobEvent {
                job: id,
                state: s.state,
                done: s.done,
                total: s.total,
                message: s.message,
            });
        };
        let finish = |state: &'static str, message: &str, errors: Vec<DiagnosticDto>| {
            let mut i = lock(&job.inner);
            i.state = state;
            i.message = message.into();
            i.errors = errors;
        };
        match self.run_job(&job, &|done, total, msg| {
            {
                let mut i = lock(&job.inner);
                i.done = done;
                i.total = total;
                i.message = msg.into();
            }
            emit(&job);
        }) {
            Ok(Some(plan_id)) => {
                lock(&job.inner).plan_id = Some(plan_id);
                finish("done", "ready to review", vec![]);
            }
            Ok(None) => finish("cancelled", "cancelled; nothing was changed", vec![]),
            Err(e) => finish("failed", "failed", e.diagnostics),
        }
        emit(&job);
        status_of(id, &job)
    }

    /// `Ok(None)`: cancelled.
    fn run_job(
        &self,
        job: &Job,
        progress: &dyn Fn(u32, u32, &str),
    ) -> Result<Option<u32>, CommandError> {
        let req = &job.request;
        let runner = Arc::new(CachedRunner {
            inner: read(&self.plans.runner).clone(),
            cache: Mutex::new(None),
        });
        // a live Source is read with the Project unlocked
        let mut read = None;
        if req.kind == "import" {
            if let Some(live) = self.with(|s| live_plan(s, &req.name))?? {
                progress(0, 0, "connecting");
                let location = self.live_location(&live)?;
                let reader = kpdb_introspect::connect(&live.dialect, &location)
                    .map_err(|e| cmd_err(&[e.to_diagnostic()]));
                let mut reader = reader?;
                let opts = kpdb_introspect::ReadOptions {
                    include: live.include.clone(),
                    exclude: live.exclude.clone(),
                    batch_size: req
                        .batch_size
                        .map(|b| b as usize)
                        .unwrap_or(kpdb_introspect::ReadOptions::default().batch_size),
                };
                let mut on = |p: &Progress| match p {
                    Progress::Listed { total } => {
                        progress(0, *total as u32, &format!("found {total} objects"))
                    }
                    Progress::Reading { done, total } => {
                        progress(*done as u32, *total as u32, &format!("read {done}/{total}"))
                    }
                };
                let mut ctl = Control {
                    cancel: &job.cancel,
                    progress: &mut on,
                };
                match reader.read(&opts, &mut ctl) {
                    Ok(r) => read = Some(r),
                    Err(IntrospectError::Cancelled) => return Ok(None),
                    Err(e) => return Err(cmd_err(&[e.to_diagnostic()])),
                }
            }
        }
        if job.cancel.is_cancelled() {
            return Ok(None);
        }
        progress(0, 0, "planning");
        let decisions = Decisions::default();
        let prefs = Preferences::default();
        let planned = self
            .with(|s| compute(s, req, &decisions, &prefs, read.as_ref(), &*runner))?
            .map_err(|d| cmd_err(&d))?;
        // the user may have cancelled while it planned: drop the result
        if job.cancel.is_cancelled() {
            return Ok(None);
        }
        let id = self.plans.next_plan.fetch_add(1, Ordering::SeqCst);
        *lock(&self.plans.current) = Some(StoredPlan {
            id,
            request: req.clone(),
            decisions,
            prefs,
            read,
            runner,
            planned,
        });
        Ok(Some(id))
    }

    fn live_location(&self, live: &LivePlan) -> Result<String, CommandError> {
        let conns = self.connections();
        if let Some(name) = live.connection.as_deref() {
            if conns.list().iter().any(|c| c.name == name) {
                return conns.location(name);
            }
        }
        let request = kpdb_introspect::Request {
            source: &live.source,
            dialect: &live.dialect,
            connection: live.connection.as_deref(),
            url: None,
            path: live.path.as_deref(),
        };
        kpdb_introspect::resolve_location(&request, &|k| std::env::var(k).ok())
            .map_err(|e| cmd_err(&[e.to_diagnostic()]))
    }

    // ---- reviewing and deciding -----------------------------------------

    /// The current Plan, for review.
    pub fn plan_view(&self) -> Result<PlanView, CommandError> {
        self.with(|s| {
            let cur = lock(&self.plans.current);
            let cur = cur
                .as_ref()
                .ok_or_else(|| error(NO_PLAN, "there is no Plan to review"))?;
            Ok(view(s, cur))
        })?
    }

    /// Add answers to the current Plan and plan again.
    pub fn plan_decide(&self, decision: PlanDecision) -> Result<PlanView, CommandError> {
        self.with(|s| {
            let mut guard = lock(&self.plans.current);
            let cur = guard
                .as_mut()
                .ok_or_else(|| error(NO_PLAN, "there is no Plan to decide on"))?;
            for r in &decision.renames {
                cur.decisions
                    .renames
                    .insert(r.id.clone(), QualName::new(r.schema.as_deref(), &r.name));
            }
            for r in &decision.resolutions {
                let (res, side) = match r.side.as_str() {
                    "project" => (Resolution::Project, Side::Project),
                    "source" | "code" => (Resolution::Source, Side::Code),
                    other => {
                        return Err(error(BAD_SIDE, &format!("unknown side `{other}`")));
                    }
                };
                cur.decisions.resolutions.by_key.insert(r.key.clone(), res);
                cur.prefs.by_key.insert(r.key.clone(), side);
            }
            cur.planned = compute(
                s,
                &cur.request,
                &cur.decisions,
                &cur.prefs,
                cur.read.as_ref(),
                &*cur.runner,
            )
            .map_err(|d| cmd_err(&d))?;
            Ok(view(s, cur))
        })?
    }

    // ---- applying --------------------------------------------------------

    /// Apply the current Plan (minus the excluded rows): restore point,
    /// one undoable step, save. See the module docs.
    pub fn plan_apply(&self, selection: PlanSelection) -> Result<ApplyResult, CommandError> {
        self.with(|s| {
            if s.is_dirty() {
                return Err(error(
                    UNSAVED,
                    "the Project has unsaved changes; save or discard them before applying a Plan",
                ));
            }
            let mut guard = lock(&self.plans.current);
            let cur = guard
                .as_ref()
                .ok_or_else(|| error(NO_PLAN, "there is no Plan to apply"))?;
            let excluded: HashSet<usize> = selection.excluded.iter().map(|i| *i as usize).collect();
            if !excluded.is_empty() && !matches!(cur.planned, Planned::Import(_)) {
                return Err(error(
                    NO_PARTIAL_SYNC,
                    "a sync applies as a whole; settle its conflicts instead of leaving rows out",
                ));
            }
            // the restore point comes first: nothing is applied without it
            let mut files = s.files();
            files.extend(code_files(cur));
            let label = format!("{} {}", cur.request.kind, cur.request.name);
            let rp =
                crate::restore::create(&self.data_dir(), s.dir(), &files, &label).map_err(|e| {
                    error(
                        RESTORE_FAILED,
                        &format!("cannot make a restore point, nothing was applied: {e}"),
                    )
                })?;

            let (changed, written, diagnostics) = match &cur.planned {
                Planned::Import(plan) => {
                    let chosen = select(s, plan, &excluded);
                    let applied = chosen.apply(s).map_err(Self::rejected)?;
                    let written = match s.save() {
                        Ok(w) => w,
                        Err(e) => {
                            let _ = s.undo();
                            return Err(crate::core::save_error(e));
                        }
                    };
                    (
                        applied.changed_ids,
                        written,
                        applied.warnings.iter().map(dto).collect(),
                    )
                }
                Planned::Django(p) => {
                    let a = p.apply(s).map_err(|d| cmd_err(&d))?;
                    (
                        Vec::new(),
                        a.written,
                        a.diagnostics.iter().map(dto).collect(),
                    )
                }
                Planned::Ef(p) => {
                    let a = p.apply(s).map_err(|d| cmd_err(&d))?;
                    (
                        Vec::new(),
                        a.written,
                        a.diagnostics.iter().map(dto).collect(),
                    )
                }
            };
            // A sync commits the Project files and the code together by
            // itself, behind the Session's back: read them again so the
            // Session matches the disk. That clears the undo history (the
            // code cannot be undone from here; the restore point and git
            // are the way back).
            if !matches!(cur.planned, Planned::Import(_)) {
                s.reload().map_err(|d| cmd_err(&d))?;
            }
            *guard = None;
            let restore = restore_dto(&rp);
            Ok(ApplyResult {
                event: self.event(s, changed, true),
                message: format!("Applied the Plan. {}", rp.message),
                written,
                restore,
                diagnostics,
            })
        })?
    }
}

fn restore_dto(rp: &crate::restore::RestorePoint) -> RestorePointDto {
    RestorePointDto {
        dir: rp.dir.display().to_string(),
        files: rp.files.clone(),
        absent: rp.absent.clone(),
        created_unix: rp.created_unix,
        message: rp.message.clone(),
    }
}

fn status_of(id: u32, job: &Job) -> JobStatus {
    let i = lock(&job.inner);
    JobStatus {
        job: id,
        state: i.state.into(),
        done: i.done,
        total: i.total,
        message: i.message.clone(),
        plan_id: i.plan_id,
        errors: i.errors.clone(),
    }
}

/// What a live Source needs to be read, copied out of the Project so the
/// read runs without holding it.
struct LivePlan {
    source: String,
    dialect: String,
    connection: Option<String>,
    path: Option<String>,
    include: Vec<String>,
    exclude: Vec<String>,
}

fn live_plan(s: &Session, name: &str) -> Result<Option<LivePlan>, CommandError> {
    let Some(cfg) = s.project().manifest.sources.get(name) else {
        return Ok(None);
    };
    if cfg.kind != kpdb_core::import::live::KIND {
        return Ok(None);
    }
    let cfg = kpdb_core::import::live::live_source(s, name).map_err(|d| cmd_err(&d))?;
    Ok(Some(LivePlan {
        source: name.into(),
        dialect: cfg.dialect.clone(),
        connection: cfg.connection.clone(),
        path: cfg
            .path
            .as_ref()
            .map(|p| s.dir().join(p).to_string_lossy().into_owned()),
        include: cfg.include.clone(),
        exclude: cfg.exclude.clone(),
    }))
}

fn check_request(s: &Session, req: &PlanRequest) -> Result<(), CommandError> {
    match req.kind.as_str() {
        "import" => {
            let kind = s
                .project()
                .manifest
                .sources
                .get(&req.name)
                .map(|c| c.kind.clone())
                .ok_or_else(|| {
                    error(
                        BAD_REQUEST,
                        &format!("no source `{}` in the manifest", req.name),
                    )
                })?;
            if let Some(run) = req.run_code.as_deref() {
                let fits = matches!(
                    (run, kind.as_str()),
                    ("sqlmigrate", "django") | ("ef_tools", "ef")
                );
                if !fits {
                    return Err(error(
                        RUN_CODE_MISMATCH,
                        &format!("`{run}` does not apply to a source of kind `{kind}`"),
                    ));
                }
            }
        }
        "sync" => {
            if !matches!(req.name.as_str(), "django" | "ef") {
                return Err(error(
                    BAD_REQUEST,
                    &format!("cannot sync `{}` (django or ef)", req.name),
                ));
            }
            if req.run_code.is_some() {
                return Err(error(RUN_CODE_MISMATCH, "a sync never runs project code"));
            }
        }
        other => {
            return Err(error(BAD_REQUEST, &format!("unknown plan kind `{other}`")));
        }
    }
    if let Some(run) = req.run_code.as_deref() {
        let warning = warning_text(run)
            .ok_or_else(|| error(BAD_REQUEST, &format!("unknown opt-in path `{run}`")))?;
        if !req.confirmed_run_code {
            return Err(error(
                RUN_CODE_UNCONFIRMED,
                &format!("this would run your project's code and needs your explicit confirmation. {warning}"),
            ));
        }
    }
    Ok(())
}

/// Plan once: a pure function of the Session, the request and the answers.
fn compute(
    s: &Session,
    req: &PlanRequest,
    decisions: &Decisions,
    prefs: &Preferences,
    read: Option<&ReadResult>,
    runner: &dyn ToolRunner,
) -> Result<Planned, Vec<Diagnostic>> {
    if req.kind == "sync" {
        let opts = kpdb_sync_django::sync::SyncOptions {
            path: req.path.clone(),
            prefs: prefs.clone(),
            allow_delete: req.allow_delete,
        };
        return if req.name == "django" {
            kpdb_sync_django::sync::plan_sync(s, &opts).map(|p| Planned::Django(Box::new(p)))
        } else {
            kpdb_ef::sync::plan_sync(
                s,
                &kpdb_ef::sync::SyncOptions {
                    path: opts.path,
                    prefs: opts.prefs,
                    allow_delete: opts.allow_delete,
                },
            )
            .map(|p| Planned::Ef(Box::new(p)))
        };
    }
    let name = req.name.as_str();
    let kind = s
        .project()
        .manifest
        .sources
        .get(name)
        .map(|c| c.kind.as_str());
    let plan = match kind {
        Some(kpdb_core::import::live::KIND) => {
            let read = read.cloned().ok_or_else(|| {
                vec![Diagnostic {
                    severity: kpdb_core::Severity::Error,
                    code: BAD_REQUEST,
                    message: "the live Source was not read".into(),
                    file: None,
                    line: None,
                    id_path: None,
                }]
            })?;
            kpdb_core::import::live::plan_live_with(s, name, read, decisions)?
        }
        Some(kpdb_ef::KIND) if req.run_code.as_deref() == Some("ef_tools") => {
            // confirmation was checked when the request was prepared
            kpdb_ef::tools::plan_via_tools_with(s, name, req.confirmed_run_code, runner, decisions)?
        }
        Some(kpdb_ef::KIND) => kpdb_ef::plan_source_with(s, name, decisions)?,
        Some("django") => {
            let mut options = kpdb_sync_django::Options::default();
            if req.run_code.as_deref() == Some("sqlmigrate") {
                options.sqlmigrate = Some(kpdb_sync_django::SqlMigrate {
                    python: req.python.clone().unwrap_or_else(|| "python3".into()),
                    confirmed: req.confirmed_run_code,
                });
            }
            kpdb_sync_django::plan_source_with(s, name, &options, decisions)?
        }
        _ => kpdb_core::import::plan_source_with(s, name, decisions)?,
    };
    Ok(Planned::Import(Box::new(plan)))
}

/// Code files a sync may change, relative to the Project folder.
fn code_files(cur: &StoredPlan) -> Vec<String> {
    let (root, files): (&str, Vec<&str>) = match &cur.planned {
        Planned::Import(_) => return Vec::new(),
        Planned::Django(p) => (
            &p.code_path,
            p.code_changes.iter().map(|c| c.file.as_str()).collect(),
        ),
        Planned::Ef(p) => (
            &p.code_path,
            p.code_changes.iter().map(|c| c.file.as_str()).collect(),
        ),
    };
    let set: BTreeSet<String> = files
        .into_iter()
        .map(|f| format!("{}/{f}", root.trim_end_matches('/')))
        .collect();
    set.into_iter().collect()
}

fn view(s: &Session, cur: &StoredPlan) -> PlanView {
    use kpdb_core::merge::Conflict;
    let known: HashMap<String, (String, Option<String>)> = s
        .project()
        .list(None)
        .objects
        .into_iter()
        .map(|o| (o.id, (o.kind.to_string(), o.group)))
        .collect();
    let row = |i: usize, c: &Change| -> PlanRow {
        let lookup = |id: &str| known.get(id).cloned().unwrap_or(("table".into(), None));
        let (change, kind, group) = match c {
            Change::AddGroup { parent, .. } => ("add_group", "group".to_string(), parent.clone()),
            Change::AddObject(o) => ("add_object", o.kind.clone(), o.group.clone()),
            Change::UpdateObject { id, .. } => {
                let (k, g) = lookup(id);
                ("update_object", k, g)
            }
            Change::RemoveObject { id } => {
                let (k, g) = lookup(id);
                ("remove_object", k, g)
            }
            Change::RelinkObject {
                id,
                group,
                move_group,
                ..
            } => {
                let (k, g) = lookup(id);
                (
                    "relink_object",
                    k,
                    if *move_group { group.clone() } else { g },
                )
            }
            _ => ("change", "table".to_string(), None),
        };
        PlanRow {
            index: i as u32,
            selectable: matches!(cur.planned, Planned::Import(_)),
            side: "project".into(),
            change: change.into(),
            id: c.id().into(),
            object_kind: kind,
            group,
            summary: c.describe(),
        }
    };
    let conflicts = |cs: &[Conflict]| -> Vec<ConflictDto> {
        cs.iter()
            .map(|c| ConflictDto {
                key: c.key.clone(),
                id: c.id.clone(),
                element: c.element.clone(),
                attr: c.attr.clone(),
                base: c.base.clone(),
                project: c.project.clone(),
                source: c.source.clone(),
                message: c.message.clone(),
            })
            .collect()
    };
    let code_row = |id: &str, file: &str, description: &str, n: usize| {
        let (k, g) = known.get(id).cloned().unwrap_or(("table".into(), None));
        PlanRow {
            index: n as u32,
            selectable: false,
            side: "code".into(),
            change: "code_edit".into(),
            id: id.into(),
            object_kind: k,
            group: g,
            summary: format!("{file}: {description}"),
        }
    };
    let (dialect, rows, renames, confl, diags): (String, Vec<PlanRow>, _, _, Vec<Diagnostic>) =
        match &cur.planned {
            Planned::Import(p) => (
                p.dialect.clone(),
                p.changes
                    .iter()
                    .enumerate()
                    .map(|(i, c)| row(i, c))
                    .collect(),
                p.renames
                    .iter()
                    .map(|r| RenameDto {
                        id: r.id.clone(),
                        from: r.from.display(),
                        to: r.to.display(),
                        to_schema: r.to.schema.clone(),
                        to_name: r.to.name.clone(),
                        similarity: r.similarity,
                    })
                    .collect(),
                conflicts(&p.conflicts),
                p.diagnostics.clone(),
            ),
            Planned::Django(p) => {
                let mut rows: Vec<PlanRow> = p
                    .project_changes
                    .iter()
                    .enumerate()
                    .map(|(i, c)| row(i, c))
                    .collect();
                let n = rows.len();
                rows.extend(
                    p.code_changes
                        .iter()
                        .enumerate()
                        .map(|(i, c)| code_row(&c.id, &c.file, &c.description, n + i)),
                );
                (
                    String::new(),
                    rows,
                    Vec::new(),
                    conflicts(&p.conflicts),
                    p.diagnostics.clone(),
                )
            }
            Planned::Ef(p) => {
                let mut rows: Vec<PlanRow> = p
                    .project_changes
                    .iter()
                    .enumerate()
                    .map(|(i, c)| row(i, c))
                    .collect();
                let n = rows.len();
                rows.extend(
                    p.code_changes
                        .iter()
                        .enumerate()
                        .map(|(i, c)| code_row(&c.id, &c.file, &c.description, n + i)),
                );
                (
                    String::new(),
                    rows,
                    Vec::new(),
                    conflicts(&p.conflicts),
                    p.diagnostics.clone(),
                )
            }
        };
    PlanView {
        plan_id: cur.id,
        kind: cur.request.kind.clone(),
        name: cur.request.name.clone(),
        dialect,
        rows,
        renames,
        conflicts: confl,
        diagnostics: diags.iter().map(dto).collect(),
        partial_apply: matches!(cur.planned, Planned::Import(_)),
        ran_project_code: cur.request.run_code.is_some(),
    }
}

/// The Plan without the excluded rows. Its Baseline must not claim what
/// was left out: those Objects keep their old Baseline entry (or none), so
/// the next import still offers them.
fn select(s: &Session, plan: &Plan, excluded: &HashSet<usize>) -> Plan {
    if excluded.is_empty() {
        return plan.clone();
    }
    let mut out = plan.clone();
    let kept: Vec<(usize, &Change)> = plan
        .changes
        .iter()
        .enumerate()
        .filter(|(i, _)| !excluded.contains(i))
        .collect();

    // Groups a kept Object (or kept Group) needs stay, and so do Groups
    // that never held an Object of this Plan (empty ones the Source has).
    let group_parent: HashMap<&str, Option<&str>> = plan
        .changes
        .iter()
        .filter_map(|c| match c {
            Change::AddGroup { id, parent, .. } => Some((id.as_str(), parent.as_deref())),
            _ => None,
        })
        .collect();
    let mut needed: HashSet<&str> = HashSet::new();
    for (_, c) in &kept {
        if let Change::AddObject(o) = c {
            let mut g = o.group.as_deref();
            while let Some(id) = g {
                if !needed.insert(id) {
                    break;
                }
                g = group_parent.get(id).copied().flatten();
            }
        }
    }
    let groups_with_objects: HashSet<&str> = plan
        .changes
        .iter()
        .filter_map(|c| match c {
            Change::AddObject(o) => o.group.as_deref(),
            _ => None,
        })
        .collect();
    out.changes = kept
        .into_iter()
        .filter(|(_, c)| match c {
            Change::AddGroup { id, .. } => {
                needed.contains(id.as_str()) || !groups_with_objects.contains(id.as_str())
            }
            _ => true,
        })
        .map(|(_, c)| c.clone())
        .collect();

    let old = s
        .file_text(&kpdb_core::baseline::path_for(&plan.source))
        .and_then(|t| Baseline::parse(t).ok());
    for (i, c) in plan.changes.iter().enumerate() {
        if !excluded.contains(&i) || matches!(c, Change::AddGroup { .. }) {
            continue;
        }
        let id = c.id();
        match old.as_ref().and_then(|b| b.objects.get(id)) {
            Some(prev) => {
                out.baseline.objects.insert(id.to_string(), prev.clone());
            }
            None => {
                out.baseline.objects.shift_remove(id);
            }
        }
    }
    out
}

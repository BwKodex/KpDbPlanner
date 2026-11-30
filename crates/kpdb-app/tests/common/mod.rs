//! Shared fixtures for the #48 tests: a throwaway Project folder, an
//! AppCore with its own settings file and an in-memory keychain.
#![allow(dead_code)]

use std::path::PathBuf;
use std::sync::Arc;

use kpdb_app::connections::MemorySecrets;
use kpdb_app::settings::Settings;
use kpdb_app::AppCore;

pub struct Env {
    pub root: tempfile::TempDir,
    pub project: PathBuf,
    pub app: AppCore,
    pub secrets: Arc<MemorySecrets>,
}

/// A Project folder holding `kpdb.toml` = `manifest` and the extra `files`
/// (paths relative to the Project), opened in a fresh AppCore.
pub fn env(manifest: &str, files: &[(&str, &str)]) -> Env {
    let root = tempfile::tempdir().unwrap();
    let project = root.path().join("project");
    std::fs::create_dir_all(&project).unwrap();
    std::fs::write(project.join("kpdb.toml"), manifest).unwrap();
    for (path, text) in files {
        let p = project.join(path);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }
    let app = AppCore::with_settings(Settings::open(&root.path().join("settings.json")));
    let secrets = Arc::new(MemorySecrets::default());
    app.set_secret_store(secrets.clone());
    app.set_data_dir(&root.path().join("appdata"));
    app.open_project(&project).expect("the Project opens");
    Env {
        root,
        project,
        app,
        secrets,
    }
}

pub fn read(env: &Env, rel: &str) -> String {
    std::fs::read_to_string(env.project.join(rel)).unwrap()
}

use kpdb_app::{PlanRequest, PlanView};

pub fn import_req(name: &str) -> PlanRequest {
    PlanRequest {
        kind: "import".into(),
        name: name.into(),
        path: None,
        allow_delete: false,
        run_code: None,
        confirmed_run_code: false,
        python: None,
        batch_size: None,
    }
}

pub fn sync_req(target: &str) -> PlanRequest {
    PlanRequest {
        kind: "sync".into(),
        ..import_req(target)
    }
}

/// Plan `req` and wait for the job; panics unless it finished with a Plan.
pub fn plan(env: &Env, req: PlanRequest) -> PlanView {
    let job = env.app.plan_prepare(req).expect("job starts");
    let status = env.app.plan_run(job, &|_| {});
    assert_eq!(status.state, "done", "{status:?}");
    env.app.plan_view().expect("a plan is stored")
}

/// Every file under `dir`, as (relative path, text).
pub fn all_files(dir: &std::path::Path) -> Vec<(String, String)> {
    fn walk(base: &std::path::Path, dir: &std::path::Path, out: &mut Vec<(String, String)>) {
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                walk(base, &p, out);
            } else if let Ok(t) = std::fs::read_to_string(&p) {
                out.push((p.strip_prefix(base).unwrap().display().to_string(), t));
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, dir, &mut out);
    out.sort();
    out
}

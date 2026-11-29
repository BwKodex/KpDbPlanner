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

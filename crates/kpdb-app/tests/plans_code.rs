//! Code Sources and Targets in the app (#48): the opt-in paths that run
//! project code need an explicit confirmation, and a sync restores code
//! files too.

mod common;

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

use kpdb_app::PlanSelection;

// ---- opt-in paths that run project code -------------------------------

const EF_MANIFEST: &str = "format_version = 1\nname = \"Shop\"\n\n[sources.efc]\nkind = \"ef\"\ndialect = \"postgresql\"\npath = \"ef\"\n";

struct FakeTools(Arc<AtomicU32>);

impl kpdb_ef::tools::ToolRunner for FakeTools {
    fn script(
        &self,
        _p: &std::path::Path,
        _s: &std::path::Path,
    ) -> Result<String, kpdb_core::tool::ToolError> {
        self.0.fetch_add(1, Ordering::SeqCst);
        Ok("CREATE TABLE public.thing (id int PRIMARY KEY);\n".into())
    }
}

fn ef_env() -> (common::Env, Arc<AtomicU32>) {
    let e = common::env(EF_MANIFEST, &[("ef/Placeholder.cs", "// no entities\n")]);
    let runs = Arc::new(AtomicU32::new(0));
    e.app.set_tool_runner(Arc::new(FakeTools(runs.clone())));
    (e, runs)
}

#[test]
fn running_the_ef_tools_is_refused_without_confirmation_and_nothing_runs() {
    let (e, runs) = ef_env();
    let mut req = common::import_req("efc");
    req.run_code = Some("ef_tools".into());
    let err = e.app.plan_prepare(req).unwrap_err();
    assert_eq!(err.diagnostics[0].code, "KP1610");
    assert!(
        err.diagnostics[0].message.contains("build and run"),
        "the warning is part of the refusal: {}",
        err.diagnostics[0].message
    );
    assert_eq!(runs.load(Ordering::SeqCst), 0, "project code never ran");
    // the UI shows the same warning before asking
    assert!(e
        .app
        .run_code_warning("ef_tools")
        .unwrap()
        .warning
        .contains("build and run"));
}

#[test]
fn a_confirmed_ef_tools_run_plans_once_even_after_decisions() {
    let (e, runs) = ef_env();
    let mut req = common::import_req("efc");
    req.run_code = Some("ef_tools".into());
    req.confirmed_run_code = true;
    let view = common::plan(&e, req);
    assert!(view.ran_project_code);
    assert!(view
        .rows
        .iter()
        .any(|r| r.change == "add_object" && r.id == "thing"));
    e.app.plan_decide(Default::default()).unwrap();
    assert_eq!(
        runs.load(Ordering::SeqCst),
        1,
        "deciding plans again without running the tools again"
    );
}

#[test]
fn sqlmigrate_is_refused_without_confirmation_and_the_interpreter_never_starts() {
    let manifest = "format_version = 1\n\n[sources.dj]\nkind = \"django\"\ndialect = \"postgresql\"\npath = \"web\"\n";
    let e = common::env(manifest, &[("web/manage.py", "# manage\n")]);
    let marker = e.root.path().join("python-ran");
    let fake = e.root.path().join("fake-python");
    std::fs::write(&fake, format!("#!/bin/sh\ntouch '{}'\n", marker.display())).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let mut req = common::import_req("dj");
    req.run_code = Some("sqlmigrate".into());
    req.python = Some(fake.display().to_string());
    let err = e.app.plan_prepare(req.clone()).unwrap_err();
    assert_eq!(err.diagnostics[0].code, "KP1610");
    assert!(err.diagnostics[0].message.contains("runs project code"));
    assert!(!marker.exists(), "the interpreter never started");

    // an opt-in path that does not fit the Source is refused too
    let mut wrong = common::import_req("dj");
    wrong.run_code = Some("ef_tools".into());
    wrong.confirmed_run_code = true;
    assert_eq!(
        e.app.plan_prepare(wrong).unwrap_err().diagnostics[0].code,
        "KP1611"
    );
}

// ---- sync ---------------------------------------------------------------

const SHOP: &str = r#"format_version = 1
name = "shop"

[tables.customer]
primary_key = ["id"]

[tables.customer.fields.id]
type = "integer"
identity = true

[tables.customer.fields.name]
type = "string"
length = 40
"#;

/// A Project with Django code exported into `web/` and a first sync done.
fn synced() -> common::Env {
    let e = common::env(SHOP, &[]);
    let opened = kpdb_core::open(&e.project);
    let export = kpdb_core::export::django::generate(&opened.project.expect("opens"));
    for (path, text) in &export.files {
        let p = e.project.join("web").join(path);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }
    let mut req = common::sync_req("django");
    req.path = Some("web".into());
    common::plan(&e, req.clone());
    e.app.plan_apply(PlanSelection::default()).unwrap();
    assert!(e.project.join("sync/django.sync.toml").exists());
    e
}

fn sync_req() -> kpdb_app::PlanRequest {
    let mut req = common::sync_req("django");
    req.path = Some("web".into());
    req
}

#[test]
fn a_sync_shows_project_and_code_changes_and_restores_the_code_it_rewrites() {
    let e = synced();
    // the Project changes the length; the code is untouched
    let manifest = common::read(&e, "kpdb.toml");
    std::fs::write(
        e.project.join("kpdb.toml"),
        manifest.replace("length = 40", "length = 60"),
    )
    .unwrap();
    e.app.open_project(&e.project).unwrap();
    let models_before = common::read(&e, "web/core/models.py");

    let view = common::plan(&e, sync_req());
    assert!(!view.partial_apply);
    let code_rows: Vec<_> = view.rows.iter().filter(|r| r.side == "code").collect();
    assert!(!code_rows.is_empty(), "{view:?}");
    assert!(code_rows.iter().all(|r| !r.selectable));

    let done = e.app.plan_apply(PlanSelection::default()).unwrap();
    assert!(common::read(&e, "web/core/models.py").contains("max_length=60"));
    // the restore point holds the code as it was
    let rp = &done.restore;
    assert!(rp.files.iter().any(|f| f.ends_with("models.py")), "{rp:?}");
    let stored = std::path::Path::new(&rp.dir).join("files/web/core/models.py");
    assert_eq!(std::fs::read_to_string(stored).unwrap(), models_before);
}

#[test]
fn sync_rows_cannot_be_left_out_and_conflicts_resolve_by_side() {
    let e = synced();
    let manifest = common::read(&e, "kpdb.toml");
    std::fs::write(
        e.project.join("kpdb.toml"),
        manifest.replace("length = 40", "length = 60"),
    )
    .unwrap();
    e.app.open_project(&e.project).unwrap();
    let models = common::read(&e, "web/core/models.py");
    std::fs::write(
        e.project.join("web/core/models.py"),
        models.replace("max_length=40", "max_length=80"),
    )
    .unwrap();

    let view = common::plan(&e, sync_req());
    assert_eq!(view.conflicts.len(), 1, "{view:?}");
    let err = e
        .app
        .plan_apply(PlanSelection { excluded: vec![0] })
        .unwrap_err();
    assert_eq!(err.diagnostics[0].code, "KP1612");

    let settled = e
        .app
        .plan_decide(kpdb_app::PlanDecision {
            renames: vec![],
            resolutions: vec![kpdb_app::ResolutionChoice {
                key: view.conflicts[0].key.clone(),
                side: "code".into(),
            }],
        })
        .unwrap();
    assert!(settled.conflicts.is_empty());
    e.app.plan_apply(PlanSelection::default()).unwrap();
    assert!(common::read(&e, "kpdb.toml").contains("length = 80"));
}

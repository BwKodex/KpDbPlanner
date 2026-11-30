//! Plans in the app (#48): planning shows before it writes, decisions
//! re-plan, apply is one undo step behind a restore point.

mod common;

use kpdb_app::{PlanDecision, PlanSelection, RenameChoice, ResolutionChoice};

const MANIFEST: &str = "format_version = 1\nname = \"Shop\"\n\n[sources.legacy]\nkind = \"ddl\"\ndialect = \"postgresql\"\npath = \"db\"\n";

const DDL: &str = "CREATE TABLE sales.customer (id int PRIMARY KEY, name varchar(10));
CREATE TABLE sales.invoice (id int PRIMARY KEY, customer_id int NOT NULL);
CREATE TABLE hr.employee (id int PRIMARY KEY);
";

fn shop() -> common::Env {
    common::env(MANIFEST, &[("db/a.sql", DDL)])
}

#[test]
fn a_plan_is_shown_before_anything_is_written() {
    let e = shop();
    let before = common::all_files(&e.project);
    let view = common::plan(&e, common::import_req("legacy"));

    let adds: Vec<_> = view
        .rows
        .iter()
        .filter(|r| r.change == "add_object")
        .collect();
    assert_eq!(adds.len(), 3);
    assert!(adds
        .iter()
        .all(|r| r.object_kind == "table" && r.selectable));
    assert!(adds.iter().any(|r| r.group.as_deref() == Some("hr")));
    assert!(view.rows.iter().any(|r| r.change == "add_group"));
    assert_eq!(view.kind, "import");
    assert_eq!(view.dialect, "postgresql");
    // nothing on disk, nothing in the session
    assert_eq!(common::all_files(&e.project), before);
    assert!(!e.app.summary().unwrap().status.dirty);
    assert!(e.app.summary().unwrap().objects.is_empty());
}

#[test]
fn applying_makes_a_restore_point_first_saves_and_is_one_undo_step() {
    let e = shop();
    let manifest_before = common::read(&e, "kpdb.toml");
    common::plan(&e, common::import_req("legacy"));
    let done = e.app.plan_apply(PlanSelection::default()).unwrap();

    // restore point: the manifest as it was, in the app data dir
    let rp = &done.restore;
    assert!(rp.dir.contains("appdata"), "{}", rp.dir);
    assert_eq!(
        std::fs::read_to_string(std::path::Path::new(&rp.dir).join("files/kpdb.toml")).unwrap(),
        manifest_before
    );
    assert!(done.message.contains("git"), "{}", done.message);
    assert_eq!(e.app.restore_points().unwrap().len(), 1);

    // written to disk, baseline included
    assert!(common::read(&e, "kpdb.toml").contains("[tables."));
    assert!(e.project.join("sync/legacy.baseline.toml").exists());
    assert_eq!(e.app.summary().unwrap().objects.len(), 3);
    assert!(!e.app.summary().unwrap().status.dirty);

    // one undo step takes the whole Plan back (in memory)
    e.app.undo().unwrap();
    assert!(e.app.summary().unwrap().objects.is_empty());
    // the Plan is spent
    assert!(e.app.plan_view().is_err());
}

#[test]
fn a_plan_is_not_applied_over_unsaved_work() {
    let e = shop();
    common::plan(&e, common::import_req("legacy"));
    e.app
        .set_source(kpdb_app::SourceInput {
            name: "other".into(),
            kind: "ddl".into(),
            dialect: "postgresql".into(),
            path: Some("db".into()),
            connection: None,
            include: vec![],
            exclude: vec![],
        })
        .unwrap();
    let err = e.app.plan_apply(PlanSelection::default()).unwrap_err();
    assert_eq!(err.diagnostics[0].code, "KP1601");
    assert!(e.app.restore_points().unwrap().is_empty());
}

#[test]
fn leaving_a_group_out_imports_the_rest_and_the_left_out_tables_stay_new() {
    let e = shop();
    let view = common::plan(&e, common::import_req("legacy"));
    // bulk: exclude everything in the `hr` group
    let excluded: Vec<u32> = view
        .rows
        .iter()
        .filter(|r| r.group.as_deref() == Some("hr") || r.id == "hr")
        .map(|r| r.index)
        .collect();
    assert!(!excluded.is_empty());
    e.app.plan_apply(PlanSelection { excluded }).unwrap();
    let ids: Vec<String> = e
        .app
        .summary()
        .unwrap()
        .objects
        .iter()
        .map(|o| o.id.clone())
        .collect();
    assert_eq!(ids.len(), 2, "{ids:?}");
    assert!(!ids.contains(&"employee".to_string()));

    // planning again offers exactly the table that was left out
    let again = common::plan(&e, common::import_req("legacy"));
    let adds: Vec<_> = again
        .rows
        .iter()
        .filter(|r| r.change == "add_object")
        .collect();
    assert_eq!(adds.len(), 1);
    assert_eq!(adds[0].id, "employee");
    assert!(common::read(&e, "sync/legacy.baseline.toml").contains("customer"));
}

#[test]
fn a_rename_is_asked_first_and_accepting_it_keeps_the_id() {
    let e = shop();
    common::plan(&e, common::import_req("legacy"));
    e.app.plan_apply(PlanSelection::default()).unwrap();
    std::fs::write(
        e.project.join("db/a.sql"),
        DDL.replace("sales.customer", "sales.client"),
    )
    .unwrap();
    // the Session read the DDL when planning; nothing to reload for the Project
    let view = common::plan(&e, common::import_req("legacy"));
    assert_eq!(view.renames.len(), 1, "{view:?}");
    let r = &view.renames[0];
    assert_eq!(r.id, "customer");
    assert_eq!(r.to_name, "client");

    let after = e
        .app
        .plan_decide(PlanDecision {
            renames: vec![RenameChoice {
                id: r.id.clone(),
                schema: r.to_schema.clone(),
                name: r.to_name.clone(),
            }],
            resolutions: vec![],
        })
        .unwrap();
    assert!(after.renames.is_empty());
    assert!(after.rows.iter().any(|r| r.change == "relink_object"));
    assert!(!after
        .rows
        .iter()
        .any(|r| r.change == "add_object" && r.id == "client"));
}

#[test]
fn conflicts_are_settled_one_by_one_and_apply_as_one_plan() {
    let e = shop();
    common::plan(&e, common::import_req("legacy"));
    e.app.plan_apply(PlanSelection::default()).unwrap();
    // the Project changes customer.name's length ...
    let manifest = common::read(&e, "kpdb.toml");
    assert!(manifest.contains("length = 10"), "{manifest}");
    std::fs::write(
        e.project.join("kpdb.toml"),
        manifest.replace("length = 10", "length = 20"),
    )
    .unwrap();
    e.app.open_project(&e.project).unwrap();
    // ... and so does the database
    std::fs::write(
        e.project.join("db/a.sql"),
        DDL.replace("varchar(10)", "varchar(30)"),
    )
    .unwrap();

    let view = common::plan(&e, common::import_req("legacy"));
    assert_eq!(view.conflicts.len(), 1, "{view:?}");
    let key = view.conflicts[0].key.clone();
    assert_eq!(view.conflicts[0].project.as_deref(), Some("20"));
    assert_eq!(view.conflicts[0].source.as_deref(), Some("30"));

    // unresolved: nothing changes the field
    let settled = e
        .app
        .plan_decide(PlanDecision {
            renames: vec![],
            resolutions: vec![ResolutionChoice {
                key,
                side: "source".into(),
            }],
        })
        .unwrap();
    assert!(settled.conflicts.is_empty());
    e.app.plan_apply(PlanSelection::default()).unwrap();
    assert!(common::read(&e, "kpdb.toml").contains("length = 30"));
    // one undo step for the whole resolved Plan
    e.app.undo().unwrap();
    e.app.save().unwrap();
    assert!(common::read(&e, "kpdb.toml").contains("length = 20"));
}

#[test]
fn a_plan_for_five_thousand_tables_can_be_filtered_and_left_out_by_group() {
    let mut ddl = String::new();
    for i in 0..5000 {
        ddl.push_str(&format!(
            "CREATE TABLE s{:02}.t{i:04} (id int PRIMARY KEY, name varchar(20));\n",
            i % 20
        ));
    }
    let e = common::env(MANIFEST, &[("db/big.sql", &ddl)]);
    let t = std::time::Instant::now();
    let view = common::plan(&e, common::import_req("legacy"));
    eprintln!("planned 5000 tables in {:?}", t.elapsed());
    let adds: Vec<_> = view
        .rows
        .iter()
        .filter(|r| r.change == "add_object")
        .collect();
    assert_eq!(adds.len(), 5000);
    // by Group: exactly 250 tables in each of the 20 schema Groups
    let in_s03 = adds
        .iter()
        .filter(|r| r.group.as_deref() == Some("s03"))
        .count();
    assert_eq!(in_s03, 250);

    // leave one Group out
    let excluded: Vec<u32> = view
        .rows
        .iter()
        .filter(|r| r.group.as_deref() == Some("s03") || r.id == "s03")
        .map(|r| r.index)
        .collect();
    let t = std::time::Instant::now();
    e.app.plan_apply(PlanSelection { excluded }).unwrap();
    eprintln!("applied 4750 tables in {:?}", t.elapsed());
    assert_eq!(e.app.summary().unwrap().objects.len(), 4750);
}

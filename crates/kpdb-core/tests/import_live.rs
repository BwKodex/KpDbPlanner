//! Planning a live-database Source from an already-read catalog.
mod common;

use kpdb_core::command::Session;
use kpdb_core::import::live::{live_source, plan_live, plan_live_with};
use kpdb_core::import::model::*;
use kpdb_core::import::ReadResult;
use kpdb_core::plan::Decisions;

const MANIFEST: &str = r#"format_version = 1

[sources.prod]
kind = "database"
dialect = "postgresql"
connection = "prod"
exclude = ["audit_*"]

[sources.files]
kind = "ddl"
dialect = "postgresql"
path = "db"
"#;

fn read_result() -> ReadResult {
    let mut t = SourceTable::default();
    t.columns.insert("id".into(), SourceColumn::new("integer"));
    ReadResult {
        model: SourceModel {
            objects: vec![SourceObject {
                name: QualName::new(Some("public"), "account"),
                comment: Some("Who pays".into()),
                body: ObjectBody::Table(t),
            }],
        },
        diagnostics: vec![],
    }
}

#[test]
fn a_catalog_read_becomes_a_plan_like_any_other_source() {
    let dir = common::project(&[("kpdb.toml", MANIFEST)]);
    let mut s = Session::open(&dir).unwrap();
    let plan = plan_live(&s, "prod", read_result()).unwrap();
    let ids: Vec<_> = plan.changes.iter().map(|c| c.id().to_string()).collect();
    assert_eq!(ids, ["public", "account"]);
    plan.apply(&mut s).unwrap();
    s.save().unwrap();
    let toml = common::read(&dir, "kpdb.toml");
    assert!(toml.contains("comment = \"Who pays\""), "{toml}");
    assert!(dir.join("sync/prod.baseline.toml").exists());
}

#[test]
fn only_live_sources_are_accepted() {
    let dir = common::project(&[("kpdb.toml", MANIFEST)]);
    let s = Session::open(&dir).unwrap();
    assert!(live_source(&s, "prod").is_ok());
    for (name, needle) in [("files", "not `database`"), ("nope", "no source named")] {
        let e = live_source(&s, name).unwrap_err();
        assert_eq!(e[0].code, "KP1104");
        assert!(e[0].message.contains(needle), "{}", e[0].message);
    }
}

#[test]
fn reimporting_an_unchanged_live_source_plans_nothing() {
    let dir = common::project(&[("kpdb.toml", MANIFEST)]);
    let mut s = Session::open(&dir).unwrap();
    let plan = plan_live(&s, "prod", read_result()).unwrap();
    plan.apply(&mut s).unwrap();
    s.save().unwrap();

    let s = Session::open(&dir).unwrap();
    for plan in [
        plan_live(&s, "prod", read_result()).unwrap(),
        plan_live_with(&s, "prod", read_result(), &Decisions::default()).unwrap(),
    ] {
        assert!(plan.changes.is_empty(), "{:?}", plan.changes);
        assert!(plan.conflicts.is_empty());
    }
}

//! Manifest sections for import Sources and export Targets, edited through
//! the command layer (undoable, validated, format-preserving).

mod common;

use kpdb_app::SourceInput;

const MANIFEST: &str =
    "format_version = 1\nname = \"Shop\"\n\n# keep me\n[groups.core]\ndisplay_name = \"Core\"\n";

fn ddl(name: &str) -> SourceInput {
    SourceInput {
        name: name.into(),
        kind: "ddl".into(),
        dialect: "postgresql".into(),
        path: Some("db".into()),
        connection: None,
        include: vec!["public.*".into()],
        exclude: vec![],
    }
}

#[test]
fn a_source_is_added_to_the_manifest_as_one_undoable_unsaved_edit() {
    let e = common::env(MANIFEST, &[]);
    let ev = e.app.set_source(ddl("legacy")).unwrap();
    assert!(ev.status.dirty);
    let sections = e.app.manifest_sections().unwrap();
    assert_eq!(sections.sources.len(), 1);
    assert_eq!(sections.sources[0].name, "legacy");
    assert_eq!(sections.sources[0].include, vec!["public.*".to_string()]);

    e.app.save().unwrap();
    let text = common::read(&e, "kpdb.toml");
    assert!(text.contains("[sources.legacy]"), "{text}");
    assert!(text.contains("# keep me"), "hand-written comments survive");

    e.app.undo().unwrap();
    assert!(e.app.manifest_sections().unwrap().sources.is_empty());
}

#[test]
fn editing_a_source_replaces_it_and_removing_deletes_it() {
    let e = common::env(MANIFEST, &[]);
    e.app.set_source(ddl("legacy")).unwrap();
    let mut changed = ddl("legacy");
    changed.path = Some("other".into());
    e.app.set_source(changed).unwrap();
    let s = e.app.manifest_sections().unwrap();
    assert_eq!(s.sources.len(), 1);
    assert_eq!(s.sources[0].path.as_deref(), Some("other"));
    e.app.remove_source("legacy").unwrap();
    assert!(e.app.manifest_sections().unwrap().sources.is_empty());
}

#[test]
fn a_source_that_would_break_the_manifest_is_refused() {
    let e = common::env(MANIFEST, &[]);
    let mut bad = ddl("x");
    bad.kind = "".into();
    assert!(e.app.set_source(bad).is_err());
    let err = e.app.set_source(ddl("Bad Name")).unwrap_err();
    assert_eq!(err.diagnostics[0].code, "KP1630");
    assert!(!e.app.summary().unwrap().status.dirty);
}

#[test]
fn a_secret_cannot_be_written_into_a_source() {
    let e = common::env(MANIFEST, &[]);
    let mut s = ddl("db");
    s.kind = "database".into();
    s.path = None;
    s.connection = Some("postgres://u:pw@host/db".into());
    let err = e.app.set_source(s).unwrap_err();
    assert_eq!(err.diagnostics[0].code, "KP1631");
}

#[test]
fn an_export_target_section_is_edited_as_toml_and_validated() {
    let e = common::env(MANIFEST, &[]);
    e.app
        .set_target(
            "django",
            "default_app = \"shop\"\nframework_version = \"5.2\"\n",
        )
        .unwrap();
    let t = e.app.manifest_sections().unwrap().targets;
    assert_eq!(t.len(), 1);
    assert_eq!(t[0].name, "django");
    assert!(
        t[0].toml.contains("default_app = \"shop\""),
        "{}",
        t[0].toml
    );
    e.app.save().unwrap();
    assert!(common::read(&e, "kpdb.toml").contains("[targets.django]"));

    // a value of the wrong type is rejected by the model's validation
    let err = e.app.set_target("django", "apps = 5\n").unwrap_err();
    assert!(!err.diagnostics.is_empty());
    // not TOML at all
    let err = e
        .app
        .set_target("django", "this is = = not toml")
        .unwrap_err();
    assert_eq!(err.diagnostics[0].code, "KP1632");

    e.app.remove_target("django").unwrap();
    assert!(e.app.manifest_sections().unwrap().targets.is_empty());
}

#[test]
fn a_django_source_pointing_at_the_project_folder_is_saved_with_its_relative_path() {
    let e = common::env(MANIFEST, &[]);
    let django = SourceInput {
        name: "shop-django".into(),
        kind: "django".into(),
        dialect: "postgresql".into(),
        path: Some("../shop-backend".into()),
        connection: None,
        include: vec![],
        exclude: vec![],
    };
    let ev = e.app.set_source(django).unwrap();
    assert!(ev.status.dirty, "unsaved until the Project is saved");
    e.app.save().unwrap();
    let text = common::read(&e, "kpdb.toml");
    assert!(text.contains("[sources.shop-django]"), "{text}");
    assert!(text.contains("kind = \"django\""), "{text}");
    assert!(text.contains("path = \"../shop-backend\""), "{text}");
    let s = &e.app.manifest_sections().unwrap().sources[0];
    assert_eq!(
        (s.kind.as_str(), s.path.as_deref()),
        ("django", Some("../shop-backend"))
    );
}

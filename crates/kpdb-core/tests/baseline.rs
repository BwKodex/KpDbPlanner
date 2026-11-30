//! Baselines: the per-Source snapshot file `sync/<source>.baseline.toml`.
use indexmap::IndexMap;
use kpdb_core::baseline::{path_for, Baseline};
use kpdb_core::import::model::*;

fn sample() -> Baseline {
    let mut columns = IndexMap::new();
    let mut id = SourceColumn::new("integer");
    id.bits = Some(32);
    id.nullable = false;
    id.identity = true;
    columns.insert("id".to_string(), id);
    let mut note = SourceColumn::new("string");
    note.default = Some(SourceDefault::Str {
        value: "n/a".into(),
    });
    columns.insert("Note Text".to_string(), note);
    let table = SourceTable {
        columns,
        primary_key: vec!["id".into()],
        foreign_keys: vec![SourceForeignKey {
            name: Some("fk".into()),
            columns: vec!["id".into()],
            references: QualName::new(Some("public"), "other"),
            references_columns: vec![],
            on_delete: Some("cascade".into()),
            on_update: None,
        }],
        ..SourceTable::default()
    };
    let mut b = Baseline::new("main", "postgresql");
    b.groups.insert("public".into(), "public".into());
    b.objects.insert(
        "invoice".into(),
        SourceObject {
            name: QualName::new(Some("public"), "invoice"),
            comment: Some("Bills".into()),
            body: ObjectBody::Table(table),
        },
    );
    b.objects.insert(
        "mood".into(),
        SourceObject {
            name: QualName::new(Some("public"), "mood"),
            comment: None,
            body: ObjectBody::Enum {
                values: vec!["sad".into(), "ok".into()],
            },
        },
    );
    b
}

#[test]
fn a_baseline_round_trips_through_toml() {
    let b = sample();
    let text = b.to_toml();
    assert!(text.starts_with("format_version = 1\n"), "{text}");
    let back = Baseline::parse(&text).unwrap_or_else(|e| panic!("{e}\n{text}"));
    assert_eq!(back, b);
}

#[test]
fn the_file_is_named_after_the_source() {
    assert_eq!(path_for("main"), "sync/main.baseline.toml");
}

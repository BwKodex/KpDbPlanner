//! Baselines reserve Ids: the delete impact list and the AddTable warning
//! see the Ids a Baseline still lists.
mod common;

use kpdb_core::command::{AddTable, Session};

const MANIFEST: &str = "format_version = 1\n\n[tables.keep]\n";
const BASELINE: &str = r#"format_version = 1
source = "main"
dialect = "postgresql"

[objects.keep.name]
name = "keep"

[objects.keep]
kind = "table"

[objects.gone.name]
name = "gone"

[objects.gone]
kind = "table"

[objects.keep.columns.id]
type = "integer"
"#;

fn session() -> Session {
    let dir = common::project(&[
        ("kpdb.toml", MANIFEST),
        ("sync/main.baseline.toml", BASELINE),
    ]);
    Session::open(&dir).unwrap()
}

#[test]
fn adding_an_object_with_a_baseline_id_warns() {
    let mut s = session();
    let applied = s
        .apply(&AddTable {
            id: Some("gone".into()),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(applied.warnings.len(), 1, "{:?}", applied.warnings);
    assert_eq!(applied.warnings[0].code, "KP0600");
    assert!(applied.warnings[0].message.contains("Baseline \"main\""));
}

#[test]
fn the_impact_list_names_the_baseline() {
    let s = session();
    let refs = s.impact("keep");
    assert!(
        refs.iter().any(|r| r.from.contains("Baseline \"main\"")),
        "{refs:?}"
    );
}

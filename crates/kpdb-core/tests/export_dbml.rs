//! DBML export details (seam: kpdb_core::export::dbml::export).

use kpdb_core::export::dbml::export;
use kpdb_core::project::open_source;

fn dbml(src: &str) -> String {
    let o = open_source("kpdb.toml", src);
    assert!(!o.has_errors(), "{:?}", o.diagnostics);
    export(&o.project.unwrap())
}

#[test]
fn ref_names_are_unique_across_tables() {
    let out = dbml(
        r#"format_version = 1
[tables.parent]
primary_key = ["id"]
[tables.parent.fields.id]
type = "integer"
[tables.a]
[tables.a.fields.p]
type = "integer"
[tables.a.foreign_keys.fk_p]
fields = ["p"]
references = "parent"
[tables.b]
[tables.b.fields.p]
type = "integer"
[tables.b.foreign_keys.fk_p]
fields = ["p"]
references = "parent"
"#,
    );
    let names: Vec<&str> = out
        .lines()
        .filter_map(|l| l.strip_prefix("Ref "))
        .map(|l| l.split(':').next().unwrap())
        .collect();
    assert_eq!(names.len(), 2, "{out}");
    assert_ne!(names[0], names[1], "{out}");
}

#[test]
fn unsigned_integers_widen_one_step() {
    let out = dbml(
        r#"format_version = 1
[tables.t]
[tables.t.fields.a]
type = "integer"
bits = 16
unsigned = true
[tables.t.fields.b]
type = "integer"
bits = 32
unsigned = true
[tables.t.fields.c]
type = "integer"
bits = 16
"#,
    );
    assert!(out.contains("a int"), "{out}");
    assert!(out.contains("b bigint"), "{out}");
    assert!(out.contains("c smallint"), "{out}");
}

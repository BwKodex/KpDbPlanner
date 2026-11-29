//! Seam 2: `open_source` on manifest text -> Diagnostics (and the parsed model).

use kpdb_core::{open_source, Diagnostic, Severity};

fn diags(src: &str) -> Vec<Diagnostic> {
    open_source("kpdb.toml", src).diagnostics
}

/// `severity:code` for each Diagnostic, in order.
fn summary(src: &str) -> Vec<String> {
    diags(src)
        .iter()
        .map(|d| {
            let s = if d.severity == Severity::Error {
                "E"
            } else {
                "W"
            };
            format!("{s}:{}", d.code)
        })
        .collect()
}

#[test]
fn every_field_attribute_and_constraint_kind_is_accepted() {
    let src = r#"
format_version = 1
dialects = []

[tables.parent]
primary_key = ["id"]
[tables.parent.fields.id]
type = "integer"
bits = 64
identity = true
[tables.parent.fields.a]
type = "integer"
bits = 32
unsigned = true
native = { mysql = "int unsigned" }
default = { value = 0 }
[tables.parent.fields.b]
type = "string"
length = 20
nullable = true
default = { value = "x" }
[tables.parent.fields.c]
type = "decimal"
precision = 12
scale = 2
default = { expression = "0.00" }
[tables.parent.fields.d]
type = "datetime"
timezone = true
default = { expression = "now()" }
[tables.parent.fields.e]
type = "boolean"
default = { value = false }
[tables.parent.fields.n]
type = "integer"
default = { sequence = "parent-seq" }
[tables.parent.fields.f]
type = "string"
db_name = "F"
display_name = "F"
comment = "c"
x-extra = 1
[tables.parent.unique.u_b]
fields = ["b", "f"]
db_name = "uq_b"
[tables.parent.indexes.ix_c]
fields = ["c"]
unique = true
db_name = "ix"
[tables.parent.checks.ck_a]
expression = "a >= 0"
db_name = "ck"

[tables.child]
primary_key = ["x", "y"]
[tables.child.fields.x]
type = "integer"
bits = 64
[tables.child.fields.y]
type = "integer"
bits = 32
unsigned = true
[tables.child.foreign_keys.fk_p]
fields = ["x"]
references = "parent"
references_fields = ["id"]
on_delete = "cascade"
on_update = "no_action"
db_name = "fk"
x-style = "dashed"
"#;
    assert_eq!(summary(src), Vec::<String>::new());
}

fn with_table(header: &str, body: &str) -> String {
    format!(
        "format_version = 1\n{header}\n[tables.t]\n[tables.t.fields.id]\ntype = \"integer\"\n[tables.t.fields.ref]\ntype = \"integer\"\n{body}\n"
    )
}

#[test]
fn unknown_keys_warn_in_every_new_construct_and_x_keys_are_left_alone() {
    let src = with_table(
        "",
        r#"
[tables.t.fields.d]
type = "integer"
default = { value = 1, typo = 1, x-ok = 1 }
[tables.t.unique.u]
fields = ["id"]
bogus = 1
x-ok = 1
[tables.t.indexes.i]
fields = ["id"]
bogus = 1
[tables.t.checks.c]
expression = "id > 0"
bogus = 1
[tables.t.foreign_keys.f]
fields = ["ref"]
references = "t"
references_fields = ["id"]
bogus = 1
"#,
    );
    let ds = diags(&src);
    let msgs: Vec<_> = ds.iter().map(|d| (d.code, d.message.as_str())).collect();
    assert_eq!(
        msgs,
        vec![
            ("KP0900", "unknown key `typo`"),
            ("KP0900", "unknown key `bogus`"),
            ("KP0900", "unknown key `bogus`"),
            ("KP0900", "unknown key `bogus`"),
            ("KP0900", "unknown key `bogus`"),
        ]
    );
    assert!(ds.iter().all(|d| d.severity == Severity::Warning));
}

#[test]
fn unknown_and_x_keys_are_preserved_in_the_model() {
    let opened = open_source(
        "kpdb.toml",
        &with_table(
            "x-top = 1",
            "[tables.t.fields.q]\ntype = \"string\"\nx-meta = { a = [1, 2] }\nweird = \"w\"\n",
        ),
    );
    let p = opened.project.unwrap();
    assert!(p.manifest.extra.contains_key("x-top"));
    let f = &p.manifest.tables["t"].fields["q"];
    assert!(f.extra.contains_key("x-meta"));
    assert_eq!(f.extra["weird"], kpdb_core::model::Raw::Str("w".into()));
}

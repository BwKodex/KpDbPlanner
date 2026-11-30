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

[sequences.parent-seq]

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

/// A manifest with table `t` (integer fields `id` and `ref`). `header` goes at
/// the root; `body` goes after the fields, except that `primary_key=` lines
/// are hoisted into the table's own keys.
fn with_table(header: &str, body: &str) -> String {
    let (keys, rest): (Vec<&str>, Vec<&str>) =
        body.lines().partition(|l| l.starts_with("primary_key="));
    let (keys, rest) = (keys.join("\n"), rest.join("\n"));
    format!(
        "format_version = 1\n{header}\n[tables.t]\n{keys}\n[tables.t.fields.id]\ntype = \"integer\"\n[tables.t.fields.ref]\ntype = \"integer\"\n{rest}\n"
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

/// (name, header, body, expected `severity:code` list)
type Case = (
    &'static str,
    &'static str,
    &'static str,
    &'static [&'static str],
);

fn run(cases: &[Case]) {
    let mut bad = Vec::new();
    for (name, header, body, want) in cases {
        let got = summary(&with_table(header, body));
        if got != *want {
            bad.push(format!("{name}: got {got:?}, want {want:?}"));
        }
    }
    assert!(bad.is_empty(), "\n{}", bad.join("\n"));
}

#[test]
fn invalid_field_attributes_are_errors() {
    run(&[
        (
            "bits on string",
            "",
            "[tables.t.fields.a]\ntype=\"string\"\nbits=8",
            &["E:KP0110"],
        ),
        (
            "unsigned on string",
            "",
            "[tables.t.fields.a]\ntype=\"string\"\nunsigned=true",
            &["E:KP0110"],
        ),
        (
            "length on integer",
            "",
            "[tables.t.fields.a]\ntype=\"integer\"\nlength=3",
            &["E:KP0110"],
        ),
        (
            "precision on float",
            "",
            "[tables.t.fields.a]\ntype=\"float\"\nprecision=3",
            &["E:KP0110"],
        ),
        (
            "timezone on date",
            "",
            "[tables.t.fields.a]\ntype=\"date\"\ntimezone=true",
            &["E:KP0110"],
        ),
        (
            "bits 7",
            "",
            "[tables.t.fields.a]\ntype=\"integer\"\nbits=7",
            &["E:KP0111"],
        ),
        (
            "length 0",
            "",
            "[tables.t.fields.a]\ntype=\"string\"\nlength=0",
            &["E:KP0111"],
        ),
        (
            "scale > precision",
            "",
            "[tables.t.fields.a]\ntype=\"decimal\"\nprecision=2\nscale=3",
            &["E:KP0111"],
        ),
        (
            "unknown native dialect",
            "",
            "[tables.t.fields.a]\ntype=\"string\"\nnative={oracle=\"VARCHAR2\"}",
            &["E:KP0106"],
        ),
        (
            "empty native",
            "",
            "[tables.t.fields.a]\ntype=\"string\"\nnative={mysql=\" \"}",
            &["E:KP0111"],
        ),
        (
            "unknown dialect in manifest",
            "dialects=[\"oracle\"]",
            "",
            &["E:KP0106"],
        ),
        (
            "float bits 16",
            "",
            "[tables.t.fields.a]\ntype=\"float\"\nbits=16",
            &["E:KP0111"],
        ),
        (
            "float bits 32",
            "",
            "[tables.t.fields.a]\ntype=\"float\"\nbits=32",
            &[],
        ),
        (
            "valid native",
            "",
            "[tables.t.fields.a]\ntype=\"string\"\nnative={mysql=\"TEXT\"}",
            &[],
        ),
    ]);
}

#[test]
fn invalid_defaults_and_identity_are_errors() {
    run(&[
        (
            "empty default",
            "",
            "[tables.t.fields.a]\ntype=\"string\"\ndefault={}",
            &["E:KP0112"],
        ),
        (
            "two kinds",
            "",
            "[tables.t.fields.a]\ntype=\"string\"\ndefault={value=\"a\",expression=\"b\"}",
            &["E:KP0112"],
        ),
        (
            "empty expression",
            "",
            "[tables.t.fields.a]\ntype=\"string\"\ndefault={expression=\"\"}",
            &["E:KP0112"],
        ),
        (
            "bad sequence id",
            "",
            "[tables.t.fields.a]\ntype=\"integer\"\ndefault={sequence=\"Bad Seq\"}",
            &["E:KP0112"],
        ),
        (
            "string literal for boolean",
            "",
            "[tables.t.fields.a]\ntype=\"boolean\"\ndefault={value=\"yes\"}",
            &["E:KP0112"],
        ),
        (
            "string literal for integer",
            "",
            "[tables.t.fields.a]\ntype=\"integer\"\ndefault={value=\"1\"}",
            &["E:KP0112"],
        ),
        (
            "integer literal for string",
            "",
            "[tables.t.fields.a]\ntype=\"string\"\ndefault={value=1}",
            &["E:KP0112"],
        ),
        (
            "int literal for float ok",
            "",
            "[tables.t.fields.a]\ntype=\"float\"\ndefault={value=1}",
            &[],
        ),
        (
            "identity on string",
            "",
            "[tables.t.fields.a]\ntype=\"string\"\nidentity=true",
            &["E:KP0113"],
        ),
        (
            "nullable identity",
            "",
            "[tables.t.fields.a]\ntype=\"integer\"\nidentity=true\nnullable=true",
            &["E:KP0113"],
        ),
        (
            "identity with default",
            "",
            "[tables.t.fields.a]\ntype=\"integer\"\nidentity=true\ndefault={value=1}",
            &["E:KP0113"],
        ),
    ]);
}

#[test]
fn invalid_keys_indexes_and_checks_are_errors() {
    run(&[
        (
            "duplicate pk field",
            "",
            "primary_key=[\"id\",\"id\"]",
            &["E:KP0109"],
        ),
        (
            "unique empty",
            "",
            "[tables.t.unique.u]\nfields=[]",
            &["E:KP0108"],
        ),
        (
            "unique unknown field",
            "",
            "[tables.t.unique.u]\nfields=[\"nope\"]",
            &["E:KP0104"],
        ),
        (
            "unique duplicate field",
            "",
            "[tables.t.unique.u]\nfields=[\"id\",\"id\"]",
            &["E:KP0109"],
        ),
        (
            "index unknown field",
            "",
            "[tables.t.indexes.i]\nfields=[\"nope\"]",
            &["E:KP0104"],
        ),
        (
            "index empty",
            "",
            "[tables.t.indexes.i]\nfields=[]",
            &["E:KP0108"],
        ),
        (
            "check empty",
            "",
            "[tables.t.checks.c]\nexpression=\"  \"",
            &["E:KP0116"],
        ),
        (
            "bad constraint id",
            "",
            "[tables.t.checks.Bad_C]\nexpression=\"id>0\"",
            &["E:KP0100"],
        ),
        (
            "constraint id reused across kinds",
            "",
            "[tables.t.unique.same]\nfields=[\"id\"]\n[tables.t.indexes.same]\nfields=[\"id\"]",
            &["E:KP0107"],
        ),
    ]);
}

const FK_HEAD: &str = "\n[tables.p]\nprimary_key=[\"a\",\"b\"]\n[tables.p.fields.a]\ntype=\"integer\"\nbits=32\n[tables.p.fields.b]\ntype=\"string\"\n";

#[test]
fn foreign_key_structure_and_type_mismatch() {
    run(&[
        ("empty fk fields", FK_HEAD, "[tables.t.foreign_keys.f]\nfields=[]\nreferences=\"p\"\nreferences_fields=[]", &["E:KP0108", "E:KP0115"]),
        ("composite via target pk", FK_HEAD, "[tables.t.fields.ra]\ntype=\"integer\"\nbits=32\n[tables.t.fields.rb]\ntype=\"string\"\n[tables.t.foreign_keys.f]\nfields=[\"ra\",\"rb\"]\nreferences=\"p\"", &[]),
        ("arity vs target pk", FK_HEAD, "[tables.t.foreign_keys.f]\nfields=[\"id\"]\nreferences=\"p\"", &["E:KP0115"]),
        ("arity vs explicit", FK_HEAD, "[tables.t.foreign_keys.f]\nfields=[\"id\"]\nreferences=\"p\"\nreferences_fields=[\"a\",\"b\"]", &["E:KP0115"]),
        ("type differs", FK_HEAD, "[tables.t.foreign_keys.f]\nfields=[\"id\"]\nreferences=\"p\"\nreferences_fields=[\"b\"]", &["W:KP0400"]),
        ("bits differ", FK_HEAD, "[tables.t.fields.big]\ntype=\"integer\"\nbits=64\n[tables.t.foreign_keys.f]\nfields=[\"big\"]\nreferences=\"p\"\nreferences_fields=[\"a\"]", &["W:KP0400"]),
        ("unspecified bits not compared", FK_HEAD, "[tables.t.foreign_keys.f]\nfields=[\"id\"]\nreferences=\"p\"\nreferences_fields=[\"a\"]", &[]),
        ("bad action", FK_HEAD, "[tables.t.foreign_keys.f]\nfields=[\"id\"]\nreferences=\"p\"\nreferences_fields=[\"a\"]\non_delete=\"explode\"", &["E:KP0114"]),
        ("all actions ok", FK_HEAD, "[tables.t.foreign_keys.f]\nfields=[\"id\"]\nreferences=\"p\"\nreferences_fields=[\"a\"]\non_delete=\"set_null\"\non_update=\"restrict\"", &[]),
    ]);
}

#[test]
fn dialect_warnings_only_for_declared_dialects() {
    let body = "[sequences.s1]\n[tables.t.fields.u]\ntype=\"integer\"\nunsigned=true\n[tables.t.fields.z]\ntype=\"datetime\"\ntimezone=true\n[tables.t.fields.e]\ntype=\"enum\"\n[tables.t.fields.s]\ntype=\"integer\"\ndefault={sequence=\"s1\"}\n[tables.t.fields.tiny]\ntype=\"integer\"\nbits=8\n";
    run(&[
        ("none declared", "", body, &[]),
        ("empty list", "dialects=[]", body, &[]),
        // unsigned, enum (no), bits8 (no)
        (
            "postgresql",
            "dialects=[\"postgresql\"]",
            body,
            &["W:KP0300", "W:KP0306"],
        ),
        (
            "mssql",
            "dialects=[\"mssql\"]",
            body,
            &["W:KP0300", "W:KP0302"],
        ),
        (
            "mysql",
            "dialects=[\"mysql\"]",
            body,
            &["W:KP0301", "W:KP0303"],
        ),
        ("mariadb", "dialects=[\"mariadb\"]", body, &["W:KP0301"]),
        (
            "sqlite",
            "dialects=[\"sqlite\"]",
            body,
            &["W:KP0300", "W:KP0301", "W:KP0302", "W:KP0303"],
        ),
    ]);
}

#[test]
fn native_type_silences_that_dialects_type_warnings() {
    let body = "[sequences.s1]\n[tables.t.fields.u]\ntype=\"integer\"\nunsigned=true\nnative={postgresql=\"numeric(10)\"}\n";
    run(&[
        (
            "native for declared",
            "dialects=[\"postgresql\"]",
            body,
            &[],
        ),
        (
            "native for other",
            "dialects=[\"mssql\"]",
            body,
            &["W:KP0300"],
        ),
    ]);
}

#[test]
fn set_default_action_and_sqlite_identity_warn_for_declared_dialects() {
    let fk = "[tables.t.foreign_keys.f]\nfields=[\"ref\"]\nreferences=\"t\"\nreferences_fields=[\"id\"]\non_delete=\"set_default\"";
    run(&[
        ("mysql", "dialects=[\"mysql\"]", fk, &["W:KP0304"]),
        ("postgresql", "dialects=[\"postgresql\"]", fk, &[]),
        ("undeclared", "", fk, &[]),
        (
            "sqlite identity not sole pk",
            "dialects=[\"sqlite\"]",
            "primary_key=[\"id\",\"ref\"]\n[tables.t.fields.n]\ntype=\"integer\"\nidentity=true",
            &["W:KP0305"],
        ),
        (
            "sqlite identity sole pk",
            "dialects=[\"sqlite\"]",
            "primary_key=[\"id\"]",
            &[],
        ),
    ]);
}

#[test]
fn warnings_do_not_make_the_project_unopenable() {
    let opened = open_source(
        "kpdb.toml",
        &with_table(
            "dialects=[\"sqlite\"]",
            "[tables.t.fields.e]\ntype=\"enum\"\nmystery=1",
        ),
    );
    assert!(opened.project.is_some());
    assert!(!opened.has_errors());
    assert_eq!(opened.diagnostics.len(), 2); // enum + unknown key
}

#[test]
fn diagnostics_are_located_and_carry_id_paths() {
    let src = with_table("", "[tables.t.fields.a]\ntype=\"string\"\nbits=8\n");
    let d = &diags(&src)[0];
    assert_eq!(d.code, "KP0110");
    assert_eq!(d.id_path.as_deref(), Some("t.a"));
    assert_eq!(d.line, Some(11));
}

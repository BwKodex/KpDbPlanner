//! Seam 2: `open_source` on manifest text -> Diagnostics, for the non-Table
//! Object kinds (views, procedures, triggers, sequences, enums).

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

const BASE: &str = r#"
format_version = 1
dialects = ["postgresql"]

[groups.sales]

[tables.customer]
group = "sales"
primary_key = ["id"]
[tables.customer.fields.id]
type = "integer"
"#;

fn with(extra: &str) -> String {
    format!("{BASE}\n{extra}")
}

#[test]
fn every_object_kind_is_accepted() {
    let src = with(
        r#"
[views.active_customer]
group = "sales"
db_name = "v_active_customer"
display_name = "Active customers"
comment = "Customers with recent orders."
depends_on = ["customer"]
definition = "select * from customer"

[procedures.purge_customer]
group = "sales"
definition = "begin delete from customer; end"

[triggers.customer_audit]
group = "sales"
table = "customer"
timing = "after"
events = ["insert", "update"]
definition = "insert into audit values (1)"

[sequences.invoice_no]
start = 1000
increment = 1
min_value = 1
max_value = 999999
cycle = false

[enums.status]
group = "sales"
[enums.status.values.active]
[enums.status.values.closed]
value = "C"
display_name = "Closed"
comment = "No longer active."
"#,
    );
    assert_eq!(summary(&src), Vec::<String>::new());
}

#[test]
fn an_id_is_unique_across_object_kinds() {
    let src = with(
        r#"
[views.customer]
depends_on = ["sales"]
"#,
    );
    let d = diags(&src);
    let dup: Vec<_> = d.iter().filter(|d| d.code == "KP0117").collect();
    assert_eq!(dup.len(), 1, "{d:?}");
    assert_eq!(dup[0].severity, Severity::Error);
    assert_eq!(dup[0].id_path.as_deref(), Some("customer"));
    // Reported at the later definition, and names the earlier kind.
    assert_eq!(dup[0].line, Some(14));
    assert!(dup[0].message.contains("table"), "{}", dup[0].message);
}

#[test]
fn a_view_dependency_must_name_an_existing_object() {
    let src = with(
        r#"
[views.a]
depends_on = ["customer", "ghost", "b"]
[views.b]
depends_on = ["a"]
"#,
    );
    let d = diags(&src);
    assert_eq!(summary(&src), ["E:KP0118"], "{d:?}");
    assert_eq!(d[0].id_path.as_deref(), Some("a"));
    assert!(d[0].message.contains("ghost"));
    assert_eq!(d[0].line, Some(15));
}

#[test]
fn a_view_cannot_depend_on_itself_and_a_group_is_not_an_object() {
    let src = with(
        r#"
[views.a]
depends_on = ["a", "sales"]
"#,
    );
    assert_eq!(summary(&src), ["E:KP0118", "E:KP0118"]);
}

#[test]
fn a_trigger_must_name_an_existing_table() {
    let src = with(
        r#"
[views.v]
[triggers.t1]
table = "customer"
[triggers.t2]
table = "ghost"
[triggers.t3]
table = "v"
"#,
    );
    let d = diags(&src);
    let codes: Vec<_> = d
        .iter()
        .map(|d| (d.code, d.id_path.clone().unwrap()))
        .collect();
    assert_eq!(
        codes,
        [("KP0119", "t2".to_string()), ("KP0119", "t3".to_string())]
    );
}

#[test]
fn a_field_enum_reference_must_name_an_existing_enum() {
    let src = r#"
format_version = 1
[enums.status]
[enums.status.values.a]
[sequences.seq]

[tables.t.fields.ok]
type = "enum"
enum = "status"
[tables.t.fields.missing]
type = "enum"
enum = "ghost"
[tables.t.fields.wrong_kind]
type = "enum"
enum = "seq"
[tables.t.fields.bare]
type = "enum"
[tables.t.fields.not_enum]
type = "string"
enum = "status"
"#;
    let d = diags(src);
    let got: Vec<_> = d
        .iter()
        .map(|d| (d.code, d.id_path.clone().unwrap()))
        .collect();
    assert_eq!(
        got,
        [
            ("KP0120", "t.missing".to_string()),
            ("KP0120", "t.wrong_kind".to_string()),
            ("KP0110", "t.not_enum".to_string()),
        ]
    );
}

#[test]
fn a_default_sequence_must_name_an_existing_sequence() {
    let src = r#"
format_version = 1
[sequences.invoice_no]
[enums.e]
[enums.e.values.a]

[tables.t.fields.ok]
type = "integer"
default = { sequence = "invoice_no" }
[tables.t.fields.missing]
type = "integer"
default = { sequence = "ghost" }
[tables.t.fields.wrong_kind]
type = "integer"
default = { sequence = "e" }
"#;
    let d = diags(src);
    let got: Vec<_> = d
        .iter()
        .map(|d| (d.code, d.id_path.clone().unwrap()))
        .collect();
    assert_eq!(
        got,
        [
            ("KP0121", "t.missing".to_string()),
            ("KP0121", "t.wrong_kind".to_string()),
        ]
    );
}

#[test]
fn objects_must_be_in_an_existing_group_and_have_valid_ids() {
    let src = with(
        r#"
[views.v1]
group = "ghost"
[procedures.Bad_Id]
group = "ghost"
[triggers.t]
table = "customer"
group = "ghost"
[sequences.s]
group = "ghost"
[enums.e]
group = "ghost"
[enums.e.values.a]
"#,
    );
    assert_eq!(
        summary(&src),
        ["E:KP0102", "E:KP0100", "E:KP0102", "E:KP0102", "E:KP0102", "E:KP0102"]
    );
}

#[test]
fn trigger_sequence_and_enum_attributes_are_checked() {
    let src = with(
        r#"
[triggers.bad_timing]
table = "customer"
timing = "during"
[triggers.bad_event]
table = "customer"
events = ["insert", "truncate"]
[triggers.repeated_event]
table = "customer"
events = ["insert", "insert"]
[sequences.zero_step]
increment = 0
[sequences.inverted]
min_value = 10
max_value = 1
[enums.empty]
[enums.dup_db_value]
[enums.dup_db_value.values.a]
value = "X"
[enums.dup_db_value.values.b]
value = "X"
"#,
    );
    assert_eq!(
        summary(&src),
        ["E:KP0111", "E:KP0111", "E:KP0111", "E:KP0111", "E:KP0111", "E:KP0111", "E:KP0111"]
    );
}

#[test]
fn the_same_id_in_three_kinds_reports_each_later_one() {
    let src = with(
        r#"
[sequences.thing]
[enums.thing]
[enums.thing.values.a]
[procedures.thing]
"#,
    );
    // Kind order is table, view, procedure, trigger, sequence, enum.
    let codes: Vec<_> = diags(&src).iter().map(|d| d.code).collect();
    assert_eq!(codes, ["KP0117", "KP0117"]);
}

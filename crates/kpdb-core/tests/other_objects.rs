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

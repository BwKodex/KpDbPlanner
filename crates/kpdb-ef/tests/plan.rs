//! The Source seam: a `kind = "ef"` Source in the manifest becomes a Plan
//! (a sync run against an empty Baseline) and applies to the Project.
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

use kpdb_core::command::Session;
use kpdb_core::plan::Change;
use kpdb_ef::plan_source;

static N: AtomicU32 = AtomicU32::new(0);

pub fn project(files: &[(&str, &str)]) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "kpdb-ef-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::SeqCst)
    ));
    for (name, content) in files {
        let p = dir.join(name);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, content).unwrap();
    }
    dir
}

const MANIFEST: &str = r#"format_version = 1

[sources.shop]
kind = "ef"
dialect = "postgresql"
path = "src/Model"
"#;

const MODEL: &str = r#"
#nullable enable
public class Customer {
    public int Id { get; set; }
    public string Name { get; set; } = null!;
    public ICollection<Order> Orders { get; set; } = new List<Order>();
}
public class Order {
    public int Id { get; set; }
    public int CustomerId { get; set; }
    public Customer Customer { get; set; } = null!;
}
public class ShopContext : DbContext {
    public DbSet<Customer> Customers { get; set; }
    public DbSet<Order> Orders { get; set; }
}
"#;

#[test]
fn an_ef_source_plans_as_a_sync_run_with_an_empty_baseline() {
    let dir = project(&[
        ("kpdb.toml", MANIFEST),
        ("src/Model/Shop.cs", MODEL),
        ("src/Model/bin/Debug/Ignored.cs", "this is not C#"),
        ("src/Model/Migrations/20240101_Init.cs", "class Junk {}"),
    ]);
    let s = Session::open(&dir).unwrap();
    let plan = plan_source(&s, "shop").unwrap();
    assert!(plan.diagnostics.is_empty(), "{:?}", plan.diagnostics);
    assert_eq!(plan.source, "shop");
    assert_eq!(plan.dialect, "postgresql");
    let ids: Vec<_> = plan.changes.iter().map(|c| c.id().to_string()).collect();
    assert_eq!(ids, ["customers", "orders"]);
    let Change::AddObject(o) = &plan.changes[1] else {
        panic!()
    };
    assert_eq!(o.source.as_ref().unwrap().source, "shop");
    assert_eq!(plan.baseline.objects.len(), 2);

    let mut s = s;
    plan.apply(&mut s).unwrap();
    let written = s.save().unwrap();
    assert!(written.iter().any(|w| w == "sync/shop.baseline.toml"));
    let toml = fs::read_to_string(dir.join("kpdb.toml")).unwrap();
    assert!(toml.contains("[tables.orders.foreign_keys."), "{toml}");
    assert!(toml.contains("references = \"customers\""), "{toml}");
}

#[test]
fn markers_in_exported_code_keep_object_field_and_key_ids() {
    let code = r#"
#nullable enable
// kpdb:client
public partial class Client {
    // kpdb:client.client_id
    public int Id { get; set; }
    // kpdb:invoice.fk_client#inverse
    public ICollection<Invoice> Invoices { get; set; } = new List<Invoice>();
}
// kpdb:invoice
public partial class Invoice {
    // kpdb:invoice.invoice_no
    public int Id { get; set; }
    // kpdb:invoice.client_ref
    public int ClientId { get; set; }
    // kpdb:invoice.fk_client
    public Client Client { get; set; } = null!;
}
public partial class ShopContext : DbContext {
    public DbSet<Client> Clients => Set<Client>();
    public DbSet<Invoice> Invoices => Set<Invoice>();
}
"#;
    let dir = project(&[("kpdb.toml", MANIFEST), ("src/Model/Shop.g.cs", code)]);
    let mut s = Session::open(&dir).unwrap();
    let plan = plan_source(&s, "shop").unwrap();
    let ids: Vec<_> = plan.changes.iter().map(|c| c.id().to_string()).collect();
    assert_eq!(ids, ["client", "invoice"]);
    plan.apply(&mut s).unwrap();
    s.save().unwrap();
    let toml = fs::read_to_string(dir.join("kpdb.toml")).unwrap();
    assert!(toml.contains("[tables.client.fields.client_id]"), "{toml}");
    assert!(
        toml.contains("[tables.invoice.fields.invoice_no]"),
        "{toml}"
    );
    assert!(
        toml.contains("[tables.invoice.fields.client_ref]"),
        "{toml}"
    );
    assert!(
        toml.contains("[tables.invoice.foreign_keys.fk_client]"),
        "{toml}"
    );
    assert!(toml.contains("fields = [\"client_ref\"]"), "{toml}");
    assert!(toml.contains("primary_key = [\"invoice_no\"]"), "{toml}");
    let again = Session::open(&dir).unwrap();
    assert!(again.diagnostics().iter().all(|d| !d.is_error()));
}

#[test]
fn bad_sources_are_refused_with_a_diagnostic() {
    let manifest = r#"format_version = 1

[sources.nopath]
kind = "ef"
dialect = "postgresql"

[sources.gone]
kind = "ef"
dialect = "postgresql"
path = "nowhere"
"#;
    let dir = project(&[("kpdb.toml", manifest)]);
    let s = Session::open(&dir).unwrap();
    for (name, needle) in [
        ("nopath", "no `path`"),
        ("gone", "cannot read"),
        ("x", "no source"),
    ] {
        let err = plan_source(&s, name).unwrap_err();
        assert_eq!(err[0].code, "KP1104");
        assert!(err[0].message.contains(needle), "{:?}", err[0]);
    }
}

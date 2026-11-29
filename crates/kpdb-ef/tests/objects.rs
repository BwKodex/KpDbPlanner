//! Enums, sequences, views and inherited base-class properties.
mod common;
use common::*;
use kpdb_core::import::model::*;

#[test]
fn enums_used_by_entities_become_enum_objects_and_enum_columns() {
    let r = read_one(
        r#"
public enum Status { Draft, Sent = 5, Paid }
public enum Unused { A }
public class Invoice {
    public int Id { get; set; }
    public Status Status { get; set; }
    public Status? Previous { get; set; }
}
public class Ctx : DbContext {
    public DbSet<Invoice> Invoices { get; set; }
    protected override void OnModelCreating(ModelBuilder b) {
        b.Entity<Invoice>().Property(e => e.Status).HasDefaultValue(Status.Sent);
    }
}
"#,
    );
    assert!(r.diagnostics.is_empty(), "{:?}", r.diagnostics);
    let e = r.model.find(&QualName::new(None, "Status")).unwrap();
    let ObjectBody::Enum { values } = &e.body else {
        panic!("{e:?}")
    };
    assert_eq!(values, &["Draft", "Sent", "Paid"]);
    assert!(r.model.find(&QualName::new(None, "Unused")).is_none());
    let t = table(&r, "Invoices");
    assert_eq!(t.columns["Status"].ty, "enum");
    assert_eq!(
        t.columns["Status"].user_type,
        Some(QualName::new(None, "Status"))
    );
    assert!(!t.columns["Status"].nullable);
    assert!(t.columns["Previous"].nullable);
    assert_eq!(
        t.columns["Status"].default,
        Some(SourceDefault::Str {
            value: "Sent".into()
        })
    );
}

#[test]
fn sequences_and_views_are_objects() {
    let r = read_one(
        r#"
public class Sales { public int Id { get; set; } public decimal Amount { get; set; } }
public class Ctx : DbContext {
    public DbSet<Sales> SalesView { get; set; }
    protected override void OnModelCreating(ModelBuilder modelBuilder) {
        modelBuilder.HasSequence<long>("order_numbers", "shop")
            .StartsAt(1000).IncrementsBy(5).HasMin(1).HasMax(99999).IsCyclic();
        modelBuilder.Entity<Sales>().HasNoKey().ToView("v_sales");
    }
}
"#,
    );
    assert!(r.diagnostics.is_empty(), "{:?}", r.diagnostics);
    let s = r
        .model
        .find(&QualName::new(Some("shop"), "order_numbers"))
        .unwrap();
    assert_eq!(
        s.body,
        ObjectBody::Sequence {
            start: Some(1000),
            increment: Some(5),
            min_value: Some(1),
            max_value: Some(99999),
            cycle: Some(true)
        }
    );
    let v = r.model.find(&QualName::new(None, "v_sales")).unwrap();
    assert!(matches!(v.body, ObjectBody::View(_)), "{v:?}");
}

#[test]
fn properties_of_a_base_class_outside_the_model_are_part_of_the_entity() {
    let r = read_one(
        r#"
public abstract class Auditable {
    public DateTime CreatedAt { get; set; }
}
public abstract class Base : Auditable {
    public int Id { get; set; }
}
public class Note : Base {
    public string Text { get; set; }
}
public class Ctx : DbContext {
    public DbSet<Note> Notes { get; set; }
}
"#,
    );
    assert!(r.diagnostics.is_empty(), "{:?}", r.diagnostics);
    let t = table(&r, "Notes");
    assert_eq!(
        t.columns.keys().collect::<Vec<_>>(),
        ["CreatedAt", "Id", "Text"]
    );
    assert_eq!(t.primary_key, ["Id"]);
}

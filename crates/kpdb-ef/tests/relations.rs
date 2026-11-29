//! Navigations and foreign keys: by convention, attribute and fluent API.
mod common;
use common::*;
use kpdb_core::import::model::*;

#[test]
fn navigations_are_not_columns_and_conventions_give_foreign_keys() {
    let r = read_one(
        r#"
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
    public int? CouponId { get; set; }
    public Coupon? Coupon { get; set; }
}
public class Coupon {
    public int CouponId { get; set; }
}
public class Ctx : DbContext {
    public DbSet<Customer> Customers { get; set; }
    public DbSet<Order> Orders { get; set; }
    public DbSet<Coupon> Coupons { get; set; }
}
"#,
    );
    assert!(r.diagnostics.is_empty(), "{:?}", r.diagnostics);
    let c = table(&r, "Customers");
    assert_eq!(c.columns.keys().collect::<Vec<_>>(), ["Id", "Name"]);
    let o = table(&r, "Orders");
    assert_eq!(
        o.columns.keys().collect::<Vec<_>>(),
        ["Id", "CustomerId", "CouponId"]
    );
    assert_eq!(o.foreign_keys.len(), 2);
    let fk = &o.foreign_keys[0];
    assert_eq!(fk.columns, ["CustomerId"]);
    assert_eq!(fk.references, QualName::new(None, "Customers"));
    assert!(fk.references_columns.is_empty());
    assert_eq!(fk.on_delete.as_deref(), Some("cascade"));
    let fk = &o.foreign_keys[1];
    assert_eq!(fk.columns, ["CouponId"]);
    assert_eq!(fk.on_delete.as_deref(), Some("no_action"));
}

#[test]
fn fluent_foreign_keys_from_either_side_and_attributes() {
    let r = read_one(
        r#"
public class Customer {
    public int Id { get; set; }
    public string Code { get; set; }
    public ICollection<Order> Orders { get; set; }
    public ICollection<Invoice> Invoices { get; set; }
}
public class Order {
    public int Id { get; set; }
    public string BuyerCode { get; set; }
    public Customer Buyer { get; set; }
}
public class Invoice {
    public int Id { get; set; }
    public int OwnerRef { get; set; }
    [ForeignKey("OwnerRef")]
    public Customer Owner { get; set; }
    public int? Alt { get; set; }
    [ForeignKey("AltNav")]
    public int? AltRef { get; set; }
    public Customer AltNav { get; set; }
}
public class Ctx : DbContext {
    public DbSet<Customer> Customers { get; set; }
    public DbSet<Order> Orders { get; set; }
    public DbSet<Invoice> Invoices { get; set; }
    protected override void OnModelCreating(ModelBuilder modelBuilder) {
        modelBuilder.Entity<Order>(e => {
            e.HasOne(o => o.Buyer)
                .WithMany(c => c.Orders)
                .HasForeignKey(o => o.BuyerCode)
                .HasPrincipalKey(c => c.Code)
                .HasConstraintName("fk_order_buyer")
                .OnDelete(DeleteBehavior.Restrict);
        });
    }
}
"#,
    );
    assert!(r.diagnostics.is_empty(), "{:?}", r.diagnostics);
    let o = table(&r, "Orders");
    assert_eq!(o.foreign_keys.len(), 1);
    let fk = &o.foreign_keys[0];
    assert_eq!(fk.name.as_deref(), Some("fk_order_buyer"));
    assert_eq!(fk.columns, ["BuyerCode"]);
    assert_eq!(fk.references_columns, ["Code"]);
    assert_eq!(fk.on_delete.as_deref(), Some("restrict"));

    let i = table(&r, "Invoices");
    let cols: Vec<_> = i
        .foreign_keys
        .iter()
        .map(|f| f.columns[0].as_str())
        .collect();
    assert_eq!(cols, ["OwnerRef", "AltRef"]);
}

#[test]
fn has_many_with_one_puts_the_key_on_the_dependent() {
    let r = read_one(
        r#"
public class Blog { public int Id { get; set; } public List<Post> Posts { get; set; } }
public class Post { public int Id { get; set; } public int BlogRef { get; set; } public Blog Blog { get; set; } }
public class Ctx : DbContext {
    public DbSet<Blog> Blogs { get; set; }
    public DbSet<Post> Posts { get; set; }
    protected override void OnModelCreating(ModelBuilder b) {
        b.Entity<Blog>().HasMany(x => x.Posts).WithOne(p => p.Blog).HasForeignKey(p => p.BlogRef);
    }
}
"#,
    );
    assert!(r.diagnostics.is_empty(), "{:?}", r.diagnostics);
    let p = table(&r, "Posts");
    assert_eq!(p.foreign_keys.len(), 1, "{p:?}");
    assert_eq!(p.foreign_keys[0].columns, ["BlogRef"]);
    assert_eq!(p.foreign_keys[0].references, QualName::new(None, "Blogs"));
}

#[test]
fn shadow_keys_and_many_to_many_are_reported_not_imported() {
    let r = read_one(
        r#"
public class Tag { public int Id { get; set; } public List<Post> Posts { get; set; } }
public class Post {
    public int Id { get; set; }
    public Tag Main { get; set; }
    public List<Tag> Tags { get; set; }
}
public class Ctx : DbContext {
    public DbSet<Tag> Tags { get; set; }
    public DbSet<Post> Posts { get; set; }
    protected override void OnModelCreating(ModelBuilder b) {
        b.Entity<Post>().HasMany(p => p.Tags).WithMany(t => t.Posts);
    }
}
"#,
    );
    assert_eq!(codes(&r), ["KP1413", "KP1415"], "{:?}", r.diagnostics);
    assert!(table(&r, "Posts").foreign_keys.is_empty());
    assert_eq!(
        table(&r, "Posts").columns.keys().collect::<Vec<_>>(),
        ["Id"]
    );
}

//! Fluent configuration: `IEntityTypeConfiguration<T>` classes and
//! `OnModelCreating`, which win over attributes.
mod common;
use common::*;
use kpdb_core::import::model::*;

const ENTITY: &str = r#"
#nullable enable
public class Product {
    public int ProductKey { get; set; }
    public int Version { get; set; }
    [MaxLength(5)]
    public string Code { get; set; } = null!;
    public string? Title { get; set; }
    public decimal Price { get; set; }
    public int Stock { get; set; }
    public DateTime Added { get; set; }
}
"#;

#[test]
fn configuration_class_is_read_even_when_not_applied_by_name() {
    let r = read_one(&format!(
        "{ENTITY}{}",
        r#"
public class Ctx : DbContext {
    public DbSet<Product> Products { get; set; }
}
public class ProductConfiguration : IEntityTypeConfiguration<Product> {
    public void Configure(EntityTypeBuilder<Product> builder) {
        builder.ToTable("product", "shop", t => {
            t.HasComment("Things for sale");
            t.HasCheckConstraint("ck_price", "price >= 0");
        });
        builder.HasKey(e => new { e.ProductKey, e.Version });
        builder.Property(e => e.Code)
            .HasColumnName("code")
            .HasMaxLength(8)
            .IsRequired();
        builder.Property(e => e.Price).HasPrecision(10, 2).HasDefaultValue(0m);
        builder.Property(e => e.Title).HasColumnType("nvarchar(max)").HasComment("Display title");
        builder.Property(e => e.Stock).HasDefaultValueSql("(0)");
        builder.Property(e => e.Added).HasDefaultValueSql("now()");
        builder.HasIndex(e => e.Code, "ix_code").IsUnique();
        builder.HasIndex(e => new { e.Title, e.Price });
    }
}
"#,
    ));
    assert!(r.diagnostics.is_empty(), "{:?}", r.diagnostics);
    let o = r
        .model
        .find(&QualName::new(Some("shop"), "product"))
        .unwrap();
    assert_eq!(o.comment.as_deref(), Some("Things for sale"));
    let ObjectBody::Table(t) = &o.body else {
        panic!()
    };
    assert_eq!(t.primary_key, ["ProductKey", "Version"]);
    assert!(!t.columns["ProductKey"].identity, "composite key");
    assert!(t.columns.contains_key("code"));
    assert_eq!(t.columns["code"].length, Some(8));
    assert!(!t.columns["code"].nullable);
    assert_eq!(t.columns["Price"].precision, Some(10));
    assert_eq!(
        t.columns["Price"].default,
        Some(SourceDefault::Int { value: 0 })
    );
    assert_eq!(t.columns["Title"].native.as_deref(), Some("nvarchar(max)"));
    assert_eq!(t.columns["Title"].comment.as_deref(), Some("Display title"));
    assert_eq!(
        t.columns["Stock"].default,
        Some(SourceDefault::Expression { text: "(0)".into() })
    );
    assert_eq!(t.checks.len(), 1);
    assert_eq!(t.checks[0].name.as_deref(), Some("ck_price"));
    assert_eq!(t.checks[0].expression, "price >= 0");
    assert_eq!(t.indexes.len(), 2);
    assert_eq!(
        (t.indexes[0].name.as_deref(), t.indexes[0].unique),
        (Some("ix_code"), true)
    );
    assert_eq!(t.indexes[1].columns, ["Title", "Price"]);
    assert!(!t.indexes[1].unique);
}

#[test]
fn on_model_creating_configures_entities_inline_and_by_chain() {
    let r = read_one(&format!(
        "{ENTITY}{}",
        r#"
public class Ctx : DbContext {
    public DbSet<Product> Products { get; set; }
    protected override void OnModelCreating(ModelBuilder modelBuilder) {
        modelBuilder.HasDefaultSchema("dbo");
        modelBuilder.Entity<Product>(entity => {
            entity.ToTable("tbl_product");
            entity.HasKey(e => e.ProductKey);
            entity.Property(e => e.ProductKey).ValueGeneratedNever();
            entity.Property(e => e.Version).HasColumnName("ver");
        });
        modelBuilder.Entity<Product>().Property(e => e.Stock).HasDefaultValue(7);
    }
}
"#,
    ));
    assert!(r.diagnostics.is_empty(), "{:?}", r.diagnostics);
    let o = r
        .model
        .find(&QualName::new(Some("dbo"), "tbl_product"))
        .unwrap();
    let ObjectBody::Table(t) = &o.body else {
        panic!()
    };
    assert_eq!(t.primary_key, ["ProductKey"]);
    assert!(!t.columns["ProductKey"].identity);
    assert!(t.columns.contains_key("ver"));
    assert_eq!(
        t.columns["Stock"].default,
        Some(SourceDefault::Int { value: 7 })
    );
}

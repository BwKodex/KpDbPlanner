#nullable enable
using Microsoft.EntityFrameworkCore;

namespace Shop;

public class ShopContext : DbContext
{
    public ShopContext(DbContextOptions<ShopContext> options) : base(options)
    {
    }

    public DbSet<Customer> Customers { get; set; } = null!;
    public DbSet<Order> Orders { get; set; } = null!;
    public DbSet<OrderLine> OrderLines { get; set; } = null!;
    public DbSet<Product> Products { get; set; } = null!;

    protected override void OnModelCreating(ModelBuilder modelBuilder)
    {
        modelBuilder.HasSequence<long>("invoice_numbers", "sales")
            .StartsAt(1000)
            .IncrementsBy(1);

        modelBuilder.Entity<Customer>(entity =>
        {
            entity.HasIndex(e => e.Email, "ux_customer_email").IsUnique();
            entity.Property(e => e.Registered).HasDefaultValueSql("now()");
        });

        modelBuilder.Entity<OrderLine>(entity =>
        {
            entity.HasKey(e => new { e.OrderId, e.LineNo });
            entity.HasOne(e => e.Order)
                .WithMany(o => o.Lines)
                .HasForeignKey(e => e.OrderId)
                .OnDelete(DeleteBehavior.Cascade);
            entity.ToTable(t => t.HasCheckConstraint("ck_line_qty", "quantity > 0"));
        });

        modelBuilder.ApplyConfiguration(new ProductConfiguration());
    }
}

public class ProductConfiguration : IEntityTypeConfiguration<Product>
{
    public void Configure(EntityTypeBuilder<Product> builder)
    {
        builder.ToTable("product", t => t.HasComment("Things for sale"));
        builder.Property(e => e.Title).HasMaxLength(120).HasComment("Display title");
        builder.Property(e => e.Price).HasPrecision(10, 2).HasDefaultValue(0m);
        builder.Property(e => e.Active).HasDefaultValue(true);
    }
}

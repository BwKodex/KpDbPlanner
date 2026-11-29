#nullable enable
using System;
using System.Collections.Generic;
using System.ComponentModel.DataAnnotations;
using System.ComponentModel.DataAnnotations.Schema;

namespace Shop;

public enum OrderStatus
{
    Draft,
    Placed,
    Shipped,
}

public class Customer
{
    public int Id { get; set; }

    [Required]
    [MaxLength(80)]
    public string Name { get; set; } = null!;

    [MaxLength(200)]
    public string? Email { get; set; }

    public DateTime Registered { get; set; }

    public ICollection<Order> Orders { get; set; } = new List<Order>();
}

[Table("orders", Schema = "sales")]
public class Order
{
    public int Id { get; set; }

    public int CustomerId { get; set; }

    public Customer Customer { get; set; } = null!;

    public OrderStatus Status { get; set; }

    [Column(TypeName = "numeric(12,2)")]
    public decimal Total { get; set; }

    public DateTimeOffset? ShippedAt { get; set; }

    public List<OrderLine> Lines { get; set; } = new();
}

public class OrderLine
{
    public int OrderId { get; set; }

    public int LineNo { get; set; }

    public Order Order { get; set; } = null!;

    public Guid ProductId { get; set; }

    public Product Product { get; set; } = null!;

    public int Quantity { get; set; }
}

public class Product
{
    [Key]
    public Guid Sku { get; set; }

    public string Title { get; set; } = null!;

    public decimal Price { get; set; }

    public bool Active { get; set; }
}

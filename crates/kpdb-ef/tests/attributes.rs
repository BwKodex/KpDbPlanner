//! Data annotations: tables, columns, keys, sizes, indexes.
mod common;
use common::*;
use kpdb_core::import::model::*;

#[test]
fn attributes_name_tables_columns_keys_and_sizes() {
    let r = read_one(
        r#"
#nullable enable
using System.ComponentModel.DataAnnotations;
using System.ComponentModel.DataAnnotations.Schema;
[Table("order_lines", Schema = "sales")]
[Index(nameof(Sku), nameof(Qty), IsUnique = true, Name = "ux_sku_qty")]
[Comment("One line")]
public class OrderLine {
    [Key, DatabaseGenerated(DatabaseGeneratedOption.None)]
    [Column("line_no")]
    public int LineNo { get; set; }
    [Required, MaxLength(20)]
    public string Sku { get; set; } = null!;
    [StringLength(100)]
    public string? Note { get; set; }
    [Column(TypeName = "decimal(9,2)")]
    public decimal Price { get; set; }
    [Precision(12, 4)]
    public decimal Tax { get; set; }
    public int Qty { get; set; }
    [NotMapped]
    public int Computed { get; set; }
    public int Total => Qty * 2;
    public static int Counter { get; set; }
    private int Hidden { get; set; }
}
public class Ctx : DbContext {
    public DbSet<OrderLine> OrderLines { get; set; }
}
"#,
    );
    assert!(r.diagnostics.is_empty(), "{:?}", r.diagnostics);
    let o = r
        .model
        .find(&QualName::new(Some("sales"), "order_lines"))
        .unwrap();
    assert_eq!(o.comment.as_deref(), Some("One line"));
    let ObjectBody::Table(t) = &o.body else {
        panic!()
    };
    let names: Vec<_> = t.columns.keys().map(String::as_str).collect();
    assert_eq!(names, ["line_no", "Sku", "Note", "Price", "Tax", "Qty"]);
    assert_eq!(t.primary_key, ["line_no"]);
    assert!(!t.columns["line_no"].identity);
    assert!(!t.columns["Sku"].nullable);
    assert_eq!(t.columns["Sku"].length, Some(20));
    assert!(t.columns["Note"].nullable);
    assert_eq!(t.columns["Note"].length, Some(100));
    assert_eq!(t.columns["Price"].native.as_deref(), Some("decimal(9,2)"));
    assert_eq!(
        (t.columns["Tax"].precision, t.columns["Tax"].scale),
        (Some(12), Some(4))
    );
    assert_eq!(t.indexes.len(), 1);
    assert_eq!(t.indexes[0].name.as_deref(), Some("ux_sku_qty"));
    assert_eq!(t.indexes[0].columns, ["Sku", "Qty"]);
    assert!(t.indexes[0].unique);
}

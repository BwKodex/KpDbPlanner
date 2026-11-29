//! The reader seam: C# text in, a SourceModel and a report out.
use kpdb_core::import::model::*;
use kpdb_core::import::ReadResult;
use kpdb_ef::{read, CsFile};

fn read_one(text: &str) -> ReadResult {
    read(&[CsFile {
        path: "Model.cs".into(),
        text: text.into(),
    }])
}

fn table<'a>(r: &'a ReadResult, name: &str) -> &'a SourceTable {
    match &r.model.find(&QualName::new(None, name)).unwrap().body {
        ObjectBody::Table(t) => t,
        b => panic!("not a table: {b:?}"),
    }
}

#[test]
fn dbset_entity_becomes_a_table_with_conventional_columns() {
    let r = read_one(
        r#"
using System;
public class Customer {
    public int Id { get; set; }
    public string Name { get; set; }
    public decimal? Credit { get; set; }
    public DateTime Created { get; set; }
}
public class ShopContext : DbContext {
    public DbSet<Customer> Customers { get; set; }
}
"#,
    );
    assert!(r.diagnostics.is_empty(), "{:?}", r.diagnostics);
    let t = table(&r, "Customers");
    let cols: Vec<_> = t
        .columns
        .iter()
        .map(|(n, c)| (n.as_str(), c.ty.as_str(), c.nullable))
        .collect();
    assert_eq!(
        cols,
        [
            ("Id", "integer", false),
            ("Name", "string", true),
            ("Credit", "decimal", true),
            ("Created", "datetime", false)
        ]
    );
    assert_eq!(t.primary_key, ["Id"]);
    assert!(t.columns["Id"].identity);
    assert_eq!(t.columns["Id"].bits, Some(32));
}

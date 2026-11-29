//! Reading Django models statically into a SourceModel.
use kpdb_core::import::model::*;
use kpdb_sync_django::{read, DjangoRead, PyFile};

fn read_one(path: &str, text: &str) -> DjangoRead {
    read(&[PyFile {
        path: path.into(),
        text: text.into(),
    }])
}

fn table<'a>(r: &'a DjangoRead, name: &str) -> &'a SourceTable {
    let o = r
        .model
        .objects
        .iter()
        .find(|o| o.name.name == name)
        .unwrap_or_else(|| panic!("no table {name}: {:?}", r.model.objects));
    match &o.body {
        ObjectBody::Table(t) => t,
        _ => panic!("not a table"),
    }
}

#[test]
fn explicit_fields_become_columns_with_default_table_name() {
    let r = read_one(
        "shop/models.py",
        r#"
from django.db import models


class Customer(models.Model):
    name = models.CharField(max_length=100)
    email = models.EmailField(null=True)
    credit = models.DecimalField(max_digits=10, decimal_places=2, default=0)
    active = models.BooleanField(default=True)
"#,
    );
    assert!(r.diagnostics.is_empty(), "{:?}", r.diagnostics);
    let t = table(&r, "shop_customer");
    let cols: Vec<&str> = t.columns.keys().map(String::as_str).collect();
    assert_eq!(cols, ["id", "name", "email", "credit", "active"]);
    let id = &t.columns["id"];
    assert_eq!((id.ty.as_str(), id.identity, id.bits), ("integer", true, Some(32)));
    assert_eq!(t.primary_key, ["id"]);
    let name = &t.columns["name"];
    assert_eq!((name.ty.as_str(), name.length, name.nullable), ("string", Some(100), false));
    assert!(t.columns["email"].nullable);
    let credit = &t.columns["credit"];
    assert_eq!((credit.precision, credit.scale), (Some(10), Some(2)));
    assert_eq!(credit.default, Some(SourceDefault::Int { value: 0 }));
    assert_eq!(t.columns["active"].default, Some(SourceDefault::Bool { value: true }));
}

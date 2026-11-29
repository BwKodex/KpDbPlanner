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
    assert_eq!(
        (id.ty.as_str(), id.identity, id.bits),
        ("integer", true, Some(32))
    );
    assert_eq!(t.primary_key, ["id"]);
    let name = &t.columns["name"];
    assert_eq!(
        (name.ty.as_str(), name.length, name.nullable),
        ("string", Some(100), false)
    );
    assert!(t.columns["email"].nullable);
    let credit = &t.columns["credit"];
    assert_eq!((credit.precision, credit.scale), (Some(10), Some(2)));
    assert_eq!(credit.default, Some(SourceDefault::Int { value: 0 }));
    assert_eq!(
        t.columns["active"].default,
        Some(SourceDefault::Bool { value: true })
    );
}

fn fk<'a>(t: &'a SourceTable, col: &str) -> &'a SourceForeignKey {
    t.foreign_keys
        .iter()
        .find(|f| f.columns == [col])
        .unwrap_or_else(|| panic!("no fk on {col}: {:?}", t.foreign_keys))
}

#[test]
fn foreign_keys_become_columns_and_references_with_target_key_type() {
    let r = read_one(
        "shop/models.py",
        r#"
from django.db import models

class Customer(models.Model):
    code = models.CharField(max_length=8, primary_key=True)

class Order(models.Model):
    customer = models.ForeignKey("Customer", on_delete=models.CASCADE)
    parent = models.ForeignKey("self", null=True, on_delete=models.SET_NULL, db_column="parent_order")
    owner = models.OneToOneField(Customer, on_delete=models.PROTECT, related_name="+")
"#,
    );
    assert!(r.diagnostics.is_empty(), "{:?}", r.diagnostics);
    let t = table(&r, "shop_order");
    let cols: Vec<&str> = t.columns.keys().map(String::as_str).collect();
    assert_eq!(cols, ["id", "customer_id", "parent_order", "owner_id"]);
    let c = &t.columns["customer_id"];
    assert_eq!(
        (c.ty.as_str(), c.length, c.identity),
        ("string", Some(8), false)
    );
    let f = fk(t, "customer_id");
    assert_eq!(f.references, QualName::new(None, "shop_customer"));
    assert_eq!(f.on_delete.as_deref(), Some("cascade"));
    let p = fk(t, "parent_order");
    assert_eq!(p.references, QualName::new(None, "shop_order"));
    assert_eq!(p.on_delete.as_deref(), Some("set_null"));
    assert!(t.columns["parent_order"].nullable);
    // one-to-one: unique, and PROTECT is not a database action
    assert_eq!(fk(t, "owner_id").on_delete, None);
    assert!(t.unique.iter().any(|u| u.columns == ["owner_id"]));
}

#[test]
fn a_relation_to_an_unknown_model_keeps_the_column_and_is_reported() {
    let r = read_one(
        "shop/models.py",
        r#"
class Order(models.Model):
    user = models.ForeignKey(settings.AUTH_USER_MODEL, on_delete=models.CASCADE)
"#,
    );
    let t = table(&r, "shop_order");
    assert!(t.columns.contains_key("user_id"));
    assert!(t.foreign_keys.is_empty());
    assert_eq!(r.diagnostics.len(), 1);
    let d = &r.diagnostics[0];
    assert_eq!(d.code, "KP1352");
    assert_eq!(
        (d.file.as_deref(), d.line),
        (Some("shop/models.py"), Some(3))
    );
}

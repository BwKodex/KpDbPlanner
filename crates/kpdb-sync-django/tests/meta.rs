//! Meta options, field options and comments.
mod common;
use common::*;
use kpdb_core::import::model::*;

fn names(v: Vec<(Option<&String>, &Vec<String>)>) -> Vec<(Option<String>, Vec<String>)> {
    v.into_iter()
        .map(|(n, c)| (n.cloned(), c.clone()))
        .collect()
}

#[test]
fn meta_options_table_name_keys_indexes_constraints_and_comments() {
    let r = read_one(
        "legacy/models.py",
        r#"
class Item(models.Model):
    """The thing sold."""
    sku = models.CharField(max_length=20, unique=True, db_comment="stock keeping unit")
    code = models.CharField(max_length=5, db_index=True)
    a = models.IntegerField(db_column="col_a")
    b = models.IntegerField(db_default=models.expressions.RawSQL("7", []))
    qty = models.IntegerField()

    class Meta:
        db_table = "legacy_items"
        unique_together = [("a", "b")]
        indexes = [models.Index(fields=["code", "-qty"], name="item_code_qty")]
        constraints = [
            models.UniqueConstraint(fields=["sku", "code"], name="uq_sku_code"),
            models.CheckConstraint(condition=models.Q(models.expressions.RawSQL("qty > 0", [], output_field=models.BooleanField())), name="qty_pos"),
        ]
        db_table_comment = "items table"
"#,
    );
    assert!(r.diagnostics.is_empty(), "{:?}", r.diagnostics);
    let o = &r.model.objects[0];
    assert_eq!(o.name.name, "legacy_items");
    assert_eq!(o.comment.as_deref(), Some("items table"));
    let t = table(&r, "legacy_items");
    assert_eq!(
        t.columns["sku"].comment.as_deref(),
        Some("stock keeping unit")
    );
    assert_eq!(
        t.columns["b"].default,
        Some(SourceDefault::Expression { text: "7".into() })
    );
    let u = names(
        t.unique
            .iter()
            .map(|u| (u.name.as_ref(), &u.columns))
            .collect(),
    );
    let s = |x: &[&str]| x.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    assert!(u.contains(&(None, s(&["sku"]))));
    assert!(u.contains(&(None, s(&["col_a", "b"]))));
    assert!(u.contains(&(Some("uq_sku_code".into()), s(&["sku", "code"]))));
    let ix = names(
        t.indexes
            .iter()
            .map(|i| (i.name.as_ref(), &i.columns))
            .collect(),
    );
    assert!(ix.contains(&(None, s(&["code"]))));
    assert!(ix.contains(&(Some("item_code_qty".into()), s(&["code", "qty"]))));
    assert_eq!(t.checks.len(), 1);
    assert_eq!(t.checks[0].name.as_deref(), Some("qty_pos"));
    assert_eq!(t.checks[0].expression, "qty > 0");
}

#[test]
fn the_class_docstring_is_the_comment() {
    let r = read_one(
        "a/models.py",
        "class T(models.Model):\n    \"\"\"Just a doc.\"\"\"\n    x = models.IntegerField()\n",
    );
    assert_eq!(r.model.objects[0].comment.as_deref(), Some("Just a doc."));
}

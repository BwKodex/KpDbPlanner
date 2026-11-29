//! The SQLite reader, against database files built in a temp folder.
mod common;

use common::*;
use kpdb_core::import::model::*;
use kpdb_introspect::sqlite_reader::SqliteReader;

#[test]
fn tables_columns_keys_and_defaults_are_read_from_the_catalog() {
    let dir = tempfile::tempdir().unwrap();
    let db = sqlite_db(dir.path(), &fixture("sqlite/shop.sql"));
    let r = read_all(&mut SqliteReader::open(&db).unwrap());
    assert!(r.diagnostics.is_empty(), "{:?}", r.diagnostics);

    let customer = table(&r, "customer");
    assert_eq!(customer.primary_key, vec!["id"]);
    let id = &customer.columns["id"];
    assert_eq!(
        (id.ty.as_str(), id.bits, id.identity, id.nullable),
        ("integer", Some(64), true, false)
    );
    let email = &customer.columns["email"];
    assert_eq!(
        (email.ty.as_str(), email.length, email.nullable),
        ("string", Some(255), false)
    );
    assert!(customer.columns["name"].nullable);
    assert_eq!(
        customer.columns["created_at"].default,
        Some(SourceDefault::Expression {
            text: "CURRENT_TIMESTAMP".into()
        })
    );
    assert_eq!(customer.columns["created_at"].ty, "datetime");
    assert_eq!(
        customer.unique,
        vec![SourceUnique {
            name: None,
            columns: vec!["email".into()]
        }]
    );

    let order = table(&r, "Order");
    let total = &order.columns["total"];
    assert_eq!(
        (total.ty.as_str(), total.precision, total.scale),
        ("decimal", Some(12), Some(2))
    );
    assert_eq!(total.default, Some(SourceDefault::Int { value: 0 }));
    assert_eq!(
        order.columns["status"].default,
        Some(SourceDefault::Str {
            value: "new".into()
        })
    );
    assert_eq!(
        order.foreign_keys,
        vec![SourceForeignKey {
            name: None,
            columns: vec!["customer_id".into()],
            references: QualName::new(None, "customer"),
            references_columns: vec!["id".into()],
            on_delete: Some("cascade".into()),
            on_update: None,
        }]
    );
    assert_eq!(
        order.checks,
        vec![SourceCheck {
            name: Some("order_total_positive".into()),
            expression: "total >= 0".into()
        }]
    );
    assert_eq!(
        order.indexes,
        vec![
            SourceIndex {
                name: Some("order_customer_idx".into()),
                columns: vec!["customer_id".into()],
                unique: false
            },
            SourceIndex {
                name: Some("order_status_total_uq".into()),
                columns: vec!["status".into(), "total".into()],
                unique: true
            },
        ]
    );
    assert_eq!(table(&r, "vat").primary_key, vec!["country", "code"]);
}

#[test]
fn views_record_what_they_read_from() {
    let dir = tempfile::tempdir().unwrap();
    let db = sqlite_db(dir.path(), &fixture("sqlite/shop.sql"));
    let r = read_all(&mut SqliteReader::open(&db).unwrap());
    match &obj(&r, "open_orders").body {
        ObjectBody::View(v) => {
            assert_eq!(
                v.depends_on,
                vec![
                    QualName::new(None, "Order"),
                    QualName::new(None, "customer")
                ]
            );
            assert!(v.definition.as_deref().unwrap().starts_with("SELECT o.id"));
        }
        b => panic!("{b:?}"),
    }
}

#[test]
fn reading_leaves_the_database_file_byte_for_byte_alone() {
    let dir = tempfile::tempdir().unwrap();
    let db = sqlite_db(dir.path(), &fixture("sqlite/shop.sql"));
    let before = std::fs::read(&db).unwrap();
    let mut reader = SqliteReader::open(&db).unwrap();
    read_all(&mut reader);
    drop(reader);
    assert_eq!(std::fs::read(&db).unwrap(), before);
    // and the handle itself cannot write, even past the guard
    let reader = SqliteReader::open(&db).unwrap();
    assert!(reader.try_write_for_test().is_err());
}

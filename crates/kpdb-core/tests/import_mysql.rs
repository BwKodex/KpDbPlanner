//! MySQL (and MariaDB) DDL reader: SQL text in, Source model and report out.
use kpdb_core::import::model::*;
use kpdb_core::import::{mysql, ReadResult, SqlFile};

fn read(sql: &str) -> ReadResult {
    mysql::read(&[SqlFile {
        path: "schema.sql".into(),
        text: sql.into(),
    }])
}

fn table<'a>(r: &'a ReadResult, name: &str) -> &'a SourceTable {
    match &r
        .model
        .objects
        .iter()
        .find(|o| o.name.name == name)
        .unwrap()
        .body
    {
        ObjectBody::Table(t) => t,
        b => panic!("not a table: {b:?}"),
    }
}

#[test]
fn create_table_maps_columns_types_and_keys() {
    let r = read(
        "CREATE TABLE `customer` (
            `id` bigint NOT NULL AUTO_INCREMENT,
            `email` varchar(255) NOT NULL,
            `total` decimal(12,2) NOT NULL DEFAULT 0.00,
            `ok` tinyint(1) NOT NULL DEFAULT '1',
            `note` text,
            PRIMARY KEY (`id`)
        );",
    );
    assert!(r.diagnostics.is_empty(), "{:?}", r.diagnostics);
    let o = &r.model.objects[0];
    assert_eq!(o.name, QualName::new(None, "customer"));
    let t = table(&r, "customer");
    assert_eq!(t.primary_key, vec!["id"]);
    let id = &t.columns["id"];
    assert_eq!(
        (id.ty.as_str(), id.bits, id.identity, id.nullable),
        ("integer", Some(64), true, false)
    );
    let email = &t.columns["email"];
    assert_eq!((email.ty.as_str(), email.length), ("string", Some(255)));
    let total = &t.columns["total"];
    assert_eq!((total.precision, total.scale), (Some(12), Some(2)));
    let ok = &t.columns["ok"];
    assert_eq!(ok.ty, "boolean");
    assert_eq!(ok.native.as_deref(), Some("tinyint(1)"));
    assert_eq!(ok.default, Some(SourceDefault::Bool { value: true }));
    assert!(t.columns["note"].nullable);
}

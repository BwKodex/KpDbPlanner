//! The PostgreSQL reader. Needs a server: set `KPDB_TEST_PG_URL` and run
//! `cargo test -p kpdb-introspect -- --ignored`.
mod common;

use common::pg::TestDb;
use common::*;
use kpdb_core::import::model::*;
use kpdb_introspect::postgres_reader::PostgresReader;

/// The schema of the #39 golden case `import-pg-basic`, reused as is.
fn shop_ddl() -> String {
    let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../kpdb-cli/tests/golden/import-pg-basic/project/db/schema.sql");
    std::fs::read_to_string(p).unwrap()
}

fn shop_db() -> TestDb {
    let db = TestDb::new();
    db.run("CREATE SCHEMA billing");
    db.run(&shop_ddl());
    db
}

#[test]
#[ignore = "needs KPDB_TEST_PG_URL"]
fn catalog_gives_tables_keys_types_defaults_and_comments() {
    let db = shop_db();
    let r = read_all(&mut PostgresReader::connect(&db.url).unwrap());

    let customer = match &r
        .model
        .find(&QualName::new(Some("public"), "customer"))
        .unwrap()
        .body
    {
        ObjectBody::Table(t) => t,
        b => panic!("{b:?}"),
    };
    assert_eq!(customer.primary_key, vec!["id"]);
    let id = &customer.columns["id"];
    assert_eq!(
        (id.ty.as_str(), id.bits, id.identity, id.nullable),
        ("integer", Some(32), true, false)
    );
    assert_eq!(id.default, None, "an identity column has no default");
    assert_eq!(customer.columns["email"].length, Some(255));
    assert_eq!(
        customer.columns["created_at"].default,
        Some(SourceDefault::Expression {
            text: "now()".into()
        })
    );
    assert_eq!(
        customer.columns["email"].comment.as_deref(),
        Some("Login and contact address.")
    );
    assert_eq!(
        r.model
            .find(&QualName::new(Some("public"), "customer"))
            .unwrap()
            .comment
            .as_deref(),
        Some("People who buy things.")
    );

    let order = table(&r, "Order");
    let oid = &order.columns["id"];
    assert_eq!((oid.bits, oid.identity), (Some(64), true), "bigserial");
    assert_eq!(
        oid.default, None,
        "serial's nextval default is the identity"
    );
    let status = &order.columns["status"];
    assert_eq!(status.ty, "enum");
    assert_eq!(
        status.user_type,
        Some(QualName::new(Some("public"), "order_status"))
    );
    assert_eq!(
        status.default,
        Some(SourceDefault::Str {
            value: "new".into()
        })
    );
    assert_eq!(
        order.columns["ticket"].default,
        Some(SourceDefault::Sequence {
            name: QualName::new(Some("public"), "ticket_seq")
        })
    );
    assert_eq!(order.columns["meta"].native.as_deref(), Some("jsonb"));
    assert_eq!(order.indexes.len(), 1);
    assert_eq!(order.indexes[0].name.as_deref(), Some("order_customer_idx"));
    assert_eq!(
        order.foreign_keys[0].references,
        QualName::new(Some("public"), "customer")
    );
    assert_eq!(order.foreign_keys[0].on_delete.as_deref(), Some("cascade"));
}

#[test]
#[ignore = "needs KPDB_TEST_PG_URL"]
fn enums_sequences_and_view_dependencies_come_from_the_catalog() {
    let db = shop_db();
    let r = read_all(&mut PostgresReader::connect(&db.url).unwrap());
    match &r
        .model
        .find(&QualName::new(Some("public"), "order_status"))
        .unwrap()
        .body
    {
        ObjectBody::Enum { values } => assert_eq!(values, &["new", "paid", "shipped"]),
        b => panic!("{b:?}"),
    }
    match &obj(&r, "ticket_seq").body {
        ObjectBody::Sequence {
            start, increment, ..
        } => {
            assert_eq!((*start, *increment), (Some(1000), Some(1)))
        }
        b => panic!("{b:?}"),
    }
    // the sequences behind `serial` columns are not objects of their own
    assert!(r
        .model
        .objects
        .iter()
        .all(|o| !o.name.name.ends_with("_id_seq")));
    match &obj(&r, "open_orders").body {
        ObjectBody::View(v) => {
            assert_eq!(
                v.depends_on,
                vec![
                    QualName::new(Some("public"), "Order"),
                    QualName::new(Some("public"), "customer")
                ]
            );
            assert!(v.definition.as_deref().unwrap().contains("customer"));
        }
        b => panic!("{b:?}"),
    }
    // objects of an extension (pgcrypto, in the DDL) are not imported
    assert!(r
        .model
        .objects
        .iter()
        .all(|o| !o.name.name.starts_with("pg")));
    assert!(r.diagnostics.is_empty(), "{:?}", r.diagnostics);
}

#[test]
#[ignore = "needs KPDB_TEST_PG_URL"]
fn the_session_is_read_only_and_a_read_changes_nothing() {
    let db = shop_db();
    let mut reader = PostgresReader::connect(&db.url).unwrap();
    assert!(reader.session_is_read_only().unwrap());
    let before = db_fingerprint(&db);
    read_all(&mut reader);
    assert_eq!(db_fingerprint(&db), before);
    // the server refuses a write on that session even if a guard were bypassed
    assert!(reader.try_write_for_test().is_err());
}

/// Row counts and write counters of every user table.
fn db_fingerprint(db: &TestDb) -> String {
    let mut c = postgres::Client::connect(&db.url, postgres::NoTls).unwrap();
    c.query(
        "SELECT relname::text, n_tup_ins, n_tup_upd, n_tup_del FROM pg_stat_user_tables ORDER BY 1",
        &[],
    )
    .unwrap()
    .iter()
    .map(|r| {
        format!(
            "{}:{}:{}:{}",
            r.get::<_, String>(0),
            r.get::<_, i64>(1),
            r.get::<_, i64>(2),
            r.get::<_, i64>(3)
        )
    })
    .collect::<Vec<_>>()
    .join(",")
}

#[test]
#[ignore = "needs KPDB_TEST_PG_URL"]
fn filters_and_unmodelled_features_are_applied_and_reported() {
    let db = TestDb::with(
        "CREATE SCHEMA hr;
         CREATE TABLE hr.person (id int PRIMARY KEY, geo point, tags text[], gen int GENERATED ALWAYS AS (id * 2) STORED);
         CREATE INDEX person_expr ON hr.person (lower(id::text));
         CREATE INDEX person_part ON hr.person (id) WHERE id > 5;
         CREATE TABLE hr.audit_a (id int);
         CREATE TABLE hr.audit_b (id int);
         CREATE TABLE public.thing (id int, r int4range, CONSTRAINT thing_ex EXCLUDE USING gist (r WITH &&));
         CREATE MATERIALIZED VIEW public.mv AS SELECT 1 AS x;
         CREATE TABLE public.p (id int) PARTITION BY RANGE (id);
         CREATE TABLE public.p1 PARTITION OF public.p FOR VALUES FROM (0) TO (10);",
    );
    let opts = kpdb_introspect::ReadOptions {
        exclude: vec!["hr.audit_*".into()],
        ..Default::default()
    };
    let r = read_with(&mut PostgresReader::connect(&db.url).unwrap(), &opts).unwrap();
    let names: Vec<String> = r.model.objects.iter().map(|o| o.name.display()).collect();
    assert_eq!(names, ["hr.person", "public.p", "public.thing"]);
    let notes: Vec<(&str, Option<&str>)> = r
        .diagnostics
        .iter()
        .map(|d| (d.code, d.id_path.as_deref()))
        .collect();
    for want in [
        ("KP1102", Some("hr.person.geo")),
        ("KP1102", Some("hr.person.tags")),
        ("KP1253", Some("hr.person.gen")),
        ("KP1253", Some("hr.person")),
        ("KP1253", Some("public.thing")),
        ("KP1253", Some("public.mv")),
        ("KP1253", Some("public.p1")),
    ] {
        assert!(notes.contains(&want), "{want:?} in {notes:?}");
    }
}

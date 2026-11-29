//! PostgreSQL DDL reader: SQL text in, Source model and report out.
use kpdb_core::import::model::*;
use kpdb_core::import::{postgres, ReadResult, SqlFile};

fn read(sql: &str) -> ReadResult {
    postgres::read(&[SqlFile {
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
        "CREATE TABLE public.invoice (
            id bigserial PRIMARY KEY,
            number varchar(20) NOT NULL,
            total numeric(12,2) NOT NULL DEFAULT 0,
            paid boolean DEFAULT false,
            created timestamptz NOT NULL DEFAULT now(),
            note text
        );",
    );
    assert!(r.diagnostics.is_empty(), "{:?}", r.diagnostics);
    let o = &r.model.objects[0];
    assert_eq!(o.name, QualName::new(Some("public"), "invoice"));
    let t = table(&r, "invoice");
    assert_eq!(t.primary_key, vec!["id"]);
    let id = &t.columns["id"];
    assert_eq!(
        (id.ty.as_str(), id.bits, id.identity, id.nullable),
        ("integer", Some(64), true, false)
    );
    let number = &t.columns["number"];
    assert_eq!(
        (number.ty.as_str(), number.length, number.nullable),
        ("string", Some(20), false)
    );
    let total = &t.columns["total"];
    assert_eq!((total.precision, total.scale), (Some(12), Some(2)));
    assert_eq!(total.default, Some(SourceDefault::Int { value: 0 }));
    assert_eq!(
        t.columns["paid"].default,
        Some(SourceDefault::Bool { value: false })
    );
    assert!(t.columns["paid"].nullable);
    let created = &t.columns["created"];
    assert_eq!(
        (created.ty.as_str(), created.timezone),
        ("datetime", Some(true))
    );
    assert_eq!(
        created.default,
        Some(SourceDefault::Expression {
            text: "now()".into()
        })
    );
    assert_eq!(t.columns["note"].ty, "string");
    assert_eq!(t.columns["note"].length, None);
}

#[test]
fn inline_and_table_constraints() {
    let r = read(
        "CREATE TABLE customer (id int, code text UNIQUE, CONSTRAINT customer_pk PRIMARY KEY (id));
         CREATE TABLE ord (
            id int PRIMARY KEY,
            customer_id int NOT NULL REFERENCES customer (id) ON DELETE CASCADE,
            qty int CONSTRAINT qty_pos CHECK (qty > 0),
            region text,
            sku text,
            UNIQUE (region, sku),
            CHECK (sku <> ''),
            CONSTRAINT ord_cust FOREIGN KEY (customer_id) REFERENCES public.customer (id) ON UPDATE SET NULL
        );",
    );
    assert!(r.diagnostics.is_empty(), "{:?}", r.diagnostics);
    let c = table(&r, "customer");
    assert_eq!(c.primary_key, vec!["id"]);
    assert_eq!(
        c.unique,
        vec![SourceUnique {
            name: None,
            columns: vec!["code".into()]
        }]
    );
    let o = table(&r, "ord");
    assert_eq!(o.foreign_keys.len(), 2);
    let fk = &o.foreign_keys[0];
    assert_eq!(fk.columns, vec!["customer_id"]);
    assert_eq!(fk.references, QualName::new(Some("public"), "customer"));
    assert_eq!(fk.references_columns, vec!["id"]);
    assert_eq!(fk.on_delete.as_deref(), Some("cascade"));
    let named = &o.foreign_keys[1];
    assert_eq!(named.name.as_deref(), Some("ord_cust"));
    assert_eq!(named.on_update.as_deref(), Some("set_null"));
    assert_eq!(o.unique[0].columns, vec!["region", "sku"]);
    assert_eq!(o.checks.len(), 2);
    assert_eq!(o.checks[0].name.as_deref(), Some("qty_pos"));
    assert_eq!(o.checks[0].expression, "qty > 0");
}

#[test]
fn dump_style_alter_index_and_comments() {
    let r = read(
        "SET search_path = billing, pg_catalog;
         CREATE TABLE customer (id integer NOT NULL, name text);
         CREATE TABLE ord (id integer NOT NULL, customer_id integer, placed date);
         ALTER TABLE ONLY customer ADD CONSTRAINT customer_pkey PRIMARY KEY (id);
         ALTER TABLE ONLY ord ADD CONSTRAINT ord_fk FOREIGN KEY (customer_id) REFERENCES customer(id);
         ALTER TABLE ONLY ord ADD CONSTRAINT ord_uq UNIQUE (placed);
         CREATE UNIQUE INDEX ord_placed_idx ON ord USING btree (placed, customer_id);
         CREATE INDEX ord_cust ON billing.ord (customer_id);
         COMMENT ON TABLE customer IS 'Who pays';
         COMMENT ON COLUMN customer.name IS 'Legal name';",
    );
    assert!(r.diagnostics.is_empty(), "{:?}", r.diagnostics);
    let o = &r.model.objects[0];
    assert_eq!(o.name, QualName::new(Some("billing"), "customer"));
    assert_eq!(o.comment.as_deref(), Some("Who pays"));
    let c = table(&r, "customer");
    assert_eq!(c.primary_key, vec!["id"]);
    assert_eq!(c.columns["name"].comment.as_deref(), Some("Legal name"));
    let ord = table(&r, "ord");
    assert_eq!(ord.foreign_keys[0].name.as_deref(), Some("ord_fk"));
    assert_eq!(ord.unique[0].name.as_deref(), Some("ord_uq"));
    assert_eq!(
        ord.indexes,
        vec![
            SourceIndex {
                name: Some("ord_placed_idx".into()),
                columns: vec!["placed".into(), "customer_id".into()],
                unique: true
            },
            SourceIndex {
                name: Some("ord_cust".into()),
                columns: vec!["customer_id".into()],
                unique: false
            },
        ]
    );
}

#[test]
fn enums_sequences_and_nextval_defaults() {
    let r = read(
        "CREATE TYPE public.mood AS ENUM ('sad', 'ok', 'happy');
         CREATE SEQUENCE public.ticket_seq START WITH 100 INCREMENT BY 5 MINVALUE 1 CYCLE;
         CREATE TABLE person (
            id integer DEFAULT nextval('public.ticket_seq'::regclass) NOT NULL,
            feeling mood,
            other weirdtype
         );",
    );
    let kinds: Vec<_> = r.model.objects.iter().map(|o| o.body.kind_name()).collect();
    assert_eq!(kinds, ["enum", "sequence", "table"]);
    match &r.model.objects[0].body {
        ObjectBody::Enum { values } => assert_eq!(values, &["sad", "ok", "happy"]),
        b => panic!("{b:?}"),
    }
    match &r.model.objects[1].body {
        ObjectBody::Sequence {
            start,
            increment,
            min_value,
            cycle,
            ..
        } => assert_eq!(
            (*start, *increment, *min_value, *cycle),
            (Some(100), Some(5), Some(1), Some(true))
        ),
        b => panic!("{b:?}"),
    }
    let t = table(&r, "person");
    assert_eq!(
        t.columns["id"].default,
        Some(SourceDefault::Sequence {
            name: QualName::new(Some("public"), "ticket_seq")
        })
    );
    let f = &t.columns["feeling"];
    assert_eq!(
        (f.ty.as_str(), f.user_type.clone(), f.native.clone()),
        ("enum", Some(QualName::new(Some("public"), "mood")), None)
    );
    let o = &t.columns["other"];
    assert_eq!(
        (o.ty.as_str(), o.native.as_deref()),
        ("string", Some("weirdtype"))
    );
    assert_eq!(r.diagnostics.len(), 1);
    assert_eq!(r.diagnostics[0].code, "KP1102");
}

#[test]
fn views_depend_on_tables_and_unmodelled_statements_are_reported() {
    let r = read(
        "CREATE TABLE a (id integer GENERATED ALWAYS AS IDENTITY PRIMARY KEY);
         CREATE TABLE b (id integer);
         CREATE VIEW v AS SELECT a.id FROM a JOIN public.b ON b.id = a.id;
         CREATE EXTENSION IF NOT EXISTS pgcrypto;
         CREATE FUNCTION f() RETURNS integer AS $$ BEGIN RETURN 1; END; $$ LANGUAGE plpgsql;
         COPY a (id) FROM stdin;
         1
         2;3
         \\.
         GRANT SELECT ON a TO bob;
         CREATE TABLE c (id integer);",
    );
    let names: Vec<_> = r
        .model
        .objects
        .iter()
        .map(|o| o.name.name.as_str())
        .collect();
    assert_eq!(names, ["a", "b", "v", "c"]);
    assert!(table(&r, "a").columns["id"].identity);
    match &r.model.objects[2].body {
        ObjectBody::View(v) => {
            assert_eq!(
                v.depends_on,
                vec![
                    QualName::new(Some("public"), "a"),
                    QualName::new(Some("public"), "b")
                ]
            );
            assert!(v.definition.as_deref().unwrap().starts_with("SELECT"));
        }
        b => panic!("{b:?}"),
    }
    let codes: Vec<_> = r.diagnostics.iter().map(|d| (d.code, d.line)).collect();
    assert_eq!(
        codes,
        [
            ("KP1101", Some(4)),
            ("KP1101", Some(5)),
            ("KP1101", Some(10))
        ],
        "{:?}",
        r.diagnostics
    );
}

#[test]
fn a_failing_statement_is_reported_with_file_and_line_and_others_import() {
    let r = read(
        "-- header comment; with a semicolon\n\
         CREATE TABLE a (id integer PRIMARY KEY);\n\
         \n\
         CREATE TABLE b (\n  id integer,\n  name varchar(10 NOT NULL\n);\n\
         CREATE TABLE c (id integer);\n",
    );
    let names: Vec<_> = r
        .model
        .objects
        .iter()
        .map(|o| o.name.name.as_str())
        .collect();
    assert_eq!(names, ["a", "c"]);
    let d = &r.diagnostics;
    assert_eq!(d.len(), 1, "{d:?}");
    assert_eq!(d[0].code, "KP1100");
    assert_eq!(d[0].file.as_deref(), Some("schema.sql"));
    assert_eq!(d[0].line, Some(6));
}

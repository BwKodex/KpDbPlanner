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
            `note` text DEFAULT NULL,
            PRIMARY KEY (`id`)
        );",
    );
    // DEFAULT NULL says nothing
    assert_eq!(table(&r, "customer").columns["note"].default, None);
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

#[test]
fn keys_indexes_foreign_keys_and_checks() {
    let r = read(
        "CREATE TABLE `order` (
            `id` int NOT NULL,
            `customer_id` int NOT NULL,
            `email` varchar(100),
            `total` int,
            PRIMARY KEY (`id`),
            UNIQUE KEY `uq_email` (`email`),
            KEY `ix_customer` (`customer_id`),
            CONSTRAINT `fk_customer` FOREIGN KEY (`customer_id`) REFERENCES `customer` (`id`) ON DELETE CASCADE ON UPDATE SET NULL,
            CONSTRAINT `ck_total` CHECK (`total` >= 0)
        );
        CREATE TABLE `customer` (`id` int NOT NULL PRIMARY KEY);
        CREATE UNIQUE INDEX ix_email2 ON `order` (`email`);
        ALTER TABLE `order` ADD CONSTRAINT fk_two FOREIGN KEY (id) REFERENCES customer(id);",
    );
    assert!(r.diagnostics.is_empty(), "{:?}", r.diagnostics);
    let t = table(&r, "order");
    assert_eq!(t.unique[0].name.as_deref(), Some("uq_email"));
    assert_eq!(t.indexes[0].columns, vec!["customer_id"]);
    assert_eq!(
        (t.indexes[1].name.as_deref(), t.indexes[1].unique),
        (Some("ix_email2"), true)
    );
    let fk = &t.foreign_keys[0];
    assert_eq!(fk.references, QualName::new(None, "customer"));
    assert_eq!(fk.on_delete.as_deref(), Some("cascade"));
    assert_eq!(fk.on_update.as_deref(), Some("set_null"));
    assert_eq!(t.foreign_keys[1].name.as_deref(), Some("fk_two"));
    assert_eq!(t.checks[0].name.as_deref(), Some("ck_total"));
    assert_eq!(table(&r, "customer").primary_key, vec!["id"]);
}

#[test]
fn comments_enums_views_sequences_and_native_details() {
    let r = read(
        "CREATE TABLE `t` (
            `id` int unsigned NOT NULL AUTO_INCREMENT COMMENT 'the key',
            `status` enum('new','paid') NOT NULL DEFAULT 'new',
            `name` varchar(50) COLLATE utf8mb4_bin,
            `seen` timestamp NOT NULL DEFAULT CURRENT_TIMESTAMP ON UPDATE CURRENT_TIMESTAMP,
            PRIMARY KEY (`id`)
        ) COMMENT='A table';
        CREATE VIEW `v` AS select `t`.`id` AS `id` from `t`;
        CREATE SEQUENCE s START WITH 5 INCREMENT BY 2;",
    );
    assert!(r.diagnostics.is_empty(), "{:?}", r.diagnostics);
    let o = r.model.objects.iter().find(|o| o.name.name == "t").unwrap();
    assert_eq!(o.comment.as_deref(), Some("A table"));
    let t = table(&r, "t");
    let id = &t.columns["id"];
    assert_eq!(id.comment.as_deref(), Some("the key"));
    assert_eq!(
        (id.bits, id.native.as_deref()),
        (Some(32), Some("int unsigned"))
    );
    assert_eq!(
        t.columns["name"].native.as_deref(),
        Some("varchar(50) COLLATE utf8mb4_bin")
    );
    assert!(t.columns["seen"]
        .native
        .as_deref()
        .unwrap()
        .contains("ON UPDATE CURRENT_TIMESTAMP"));
    let status = &t.columns["status"];
    assert_eq!(status.ty, "enum");
    let e = status.user_type.clone().unwrap();
    match &r.model.find(&e).unwrap().body {
        ObjectBody::Enum { values } => {
            assert_eq!(values, &vec!["new".to_string(), "paid".into()])
        }
        b => panic!("{b:?}"),
    }
    match &r.model.find(&QualName::new(None, "v")).unwrap().body {
        ObjectBody::View(v) => assert_eq!(v.depends_on, vec![QualName::new(None, "t")]),
        b => panic!("{b:?}"),
    }
    assert!(matches!(
        r.model.find(&QualName::new(None, "s")).unwrap().body,
        ObjectBody::Sequence {
            start: Some(5),
            increment: Some(2),
            ..
        }
    ));
}

#[test]
fn unmodelled_features_are_listed_in_the_report() {
    let r = read(
        "CREATE TABLE `p` (
            `id` int NOT NULL,
            `body` text,
            KEY `ix` (`id`) USING HASH,
            FULLTEXT KEY `ft` (`body`)
        ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 AUTO_INCREMENT=7
        PARTITION BY HASH (`id`) PARTITIONS 4;
        CREATE TRIGGER trg BEFORE INSERT ON p FOR EACH ROW SET NEW.body = LOWER(NEW.body);
        GRANT SELECT ON p TO 'bob'@'%';
        SET FOREIGN_KEY_CHECKS = 0;
        DROP TABLE IF EXISTS `gone`;",
    );
    let msgs: Vec<String> = r
        .diagnostics
        .iter()
        .map(|d| format!("{} {}", d.code, d.message))
        .collect();
    let has = |needle: &str| msgs.iter().any(|m| m.contains(needle));
    assert!(
        has("KP1200 storage options of table `p` (ENGINE=InnoDB, DEFAULT CHARSET=utf8mb4)"),
        "{msgs:#?}"
    );
    assert!(has("KP1200 partitioning"), "{msgs:#?}");
    assert!(has("KP1201"), "{msgs:#?}");
    assert!(has("HASH index type"), "{msgs:#?}");
    assert!(has("FULLTEXT index `ft`"), "{msgs:#?}");
    assert!(has("trigger `trg`"), "{msgs:#?}");
    assert!(has("permissions (GRANT)"), "{msgs:#?}");
    assert_eq!(msgs.len(), 7, "{msgs:#?}");
    assert_eq!(table(&r, "p").indexes.len(), 1);
}

#[test]
fn delimiter_blocks_use_and_conditional_comments() {
    let r = read(
        "/*!40101 SET NAMES utf8mb4 */;
        USE `shop`;
        CREATE TABLE a (id int PRIMARY KEY);
        DELIMITER //
        CREATE PROCEDURE p() BEGIN SELECT 1; SELECT 2; END//
        DELIMITER ;
        CREATE TABLE b (id int, a_id int, FOREIGN KEY (a_id) REFERENCES a(id));",
    );
    assert_eq!(r.model.objects[0].name, QualName::new(Some("shop"), "a"));
    assert_eq!(
        table(&r, "b").foreign_keys[0].references,
        QualName::new(Some("shop"), "a")
    );
    let msgs: Vec<&str> = r.diagnostics.iter().map(|d| d.message.as_str()).collect();
    assert_eq!(msgs.len(), 1, "{msgs:?}");
    assert!(msgs[0].contains("stored procedure `p`"));
    assert_eq!(r.diagnostics[0].line, Some(5));
}

#[test]
fn mariadb_sequence_defaults_point_at_the_sequence() {
    let r = read(
        "CREATE SEQUENCE s START WITH 1;
        CREATE TABLE t (n bigint NOT NULL DEFAULT nextval(`s`));
        -- known gap: MariaDB's `NEXT VALUE FOR s` form does not parse
        CREATE TABLE u (m bigint DEFAULT NEXT VALUE FOR s);",
    );
    assert_eq!(r.diagnostics.len(), 1, "{:?}", r.diagnostics);
    assert_eq!(r.diagnostics[0].code, "KP1100");
    assert_eq!(
        table(&r, "t").columns["n"].default,
        Some(SourceDefault::Sequence {
            name: QualName::new(None, "s"),
        })
    );
}

#[test]
fn mariadb_uuid_is_the_uuid_logical_type_and_inet6_is_reported() {
    let r = read("CREATE TABLE t (u uuid NOT NULL, ip inet6);");
    let t = table(&r, "t");
    assert_eq!(t.columns["u"].ty, "uuid");
    assert_eq!(t.columns["u"].native.as_deref(), Some("uuid"));
    assert_eq!(r.diagnostics.len(), 1, "{:?}", r.diagnostics);
    assert_eq!(r.diagnostics[0].code, "KP1102");
}

#[test]
fn mariadb_only_syntax_that_sqlparser_cannot_read_is_a_parse_diagnostic() {
    // Known sqlparser gap: MariaDB table options. The statement is
    // skipped and reported; the rest of the file still imports.
    let r = read(
        "CREATE TABLE m (id int, name text) ENGINE=Aria TRANSACTIONAL=1 PAGE_CHECKSUM=1;
        CREATE TABLE ok (id int);",
    );
    assert_eq!(r.diagnostics.len(), 1, "{:?}", r.diagnostics);
    assert_eq!(r.diagnostics[0].code, "KP1100");
    assert_eq!(r.diagnostics[0].line, Some(1));
    assert!(r.model.find(&QualName::new(None, "ok")).is_some());
    assert!(r.model.find(&QualName::new(None, "m")).is_none());
}

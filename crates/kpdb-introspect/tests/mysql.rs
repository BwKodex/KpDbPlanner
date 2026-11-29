//! The MySQL reader against a real MySQL (set KPDB_TEST_MYSQL_URL).
mod common;

use common::mysql::{Server, TestDb};
use common::*;
use kpdb_core::import::model::*;
use kpdb_introspect::mysql_reader::MysqlReader;
use kpdb_introspect::CatalogReader;

#[test]
#[ignore = "needs KPDB_TEST_MYSQL_URL"]
fn a_table_is_read_with_its_columns_and_primary_key() {
    let db = TestDb::with(
        Server::Mysql,
        "CREATE TABLE person (
           id bigint NOT NULL AUTO_INCREMENT COMMENT 'Surrogate key',
           name varchar(40) NOT NULL,
           nick varchar(10) DEFAULT NULL,
           PRIMARY KEY (id)
         ) COMMENT='People'",
    );
    let mut reader = MysqlReader::connect(&db.url).unwrap();
    assert_eq!(reader.dialect(), "mysql");
    let r = read_all(&mut reader);
    let o = obj(&r, "person");
    assert_eq!(o.name.schema, None);
    assert_eq!(o.comment.as_deref(), Some("People"));
    let t = table(&r, "person");
    assert_eq!(t.primary_key, ["id"]);
    let id = &t.columns["id"];
    assert_eq!((id.ty.as_str(), id.bits), ("integer", Some(64)));
    assert!(id.identity && !id.nullable);
    assert_eq!(id.comment.as_deref(), Some("Surrogate key"));
    let name = &t.columns["name"];
    assert_eq!((name.ty.as_str(), name.length), ("string", Some(40)));
    assert!(!name.nullable);
    assert!(t.columns["nick"].nullable);
    assert_eq!(t.columns["nick"].default, None);
}

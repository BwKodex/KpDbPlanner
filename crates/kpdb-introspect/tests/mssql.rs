//! The SQL Server reader against a real SQL Server (set KPDB_TEST_MSSQL_URL).
mod common;

use common::mssql::TestDb;
use common::*;
use kpdb_core::import::model::*;
use kpdb_introspect::mssql_reader::MssqlReader;
use kpdb_introspect::CatalogReader;

#[test]
#[ignore = "needs KPDB_TEST_MSSQL_URL"]
fn a_table_is_read_with_its_schema_columns_and_extended_property_descriptions() {
    let db = TestDb::with(
        "CREATE SCHEMA hr
         GO
         CREATE TABLE hr.Person (
           Id bigint IDENTITY(1,1) NOT NULL,
           Name nvarchar(40) NOT NULL,
           Nick varchar(10) NULL,
           CONSTRAINT PK_Person PRIMARY KEY (Id))
         GO
         EXEC sys.sp_addextendedproperty @name=N'MS_Description', @value=N'People',
           @level0type=N'SCHEMA', @level0name=N'hr', @level1type=N'TABLE', @level1name=N'Person'
         GO
         EXEC sys.sp_addextendedproperty @name=N'MS_Description', @value=N'Surrogate key',
           @level0type=N'SCHEMA', @level0name=N'hr', @level1type=N'TABLE', @level1name=N'Person',
           @level2type=N'COLUMN', @level2name=N'Id'
         GO
         EXEC sys.sp_addextendedproperty @name=N'Other', @value=N'not a description',
           @level0type=N'SCHEMA', @level0name=N'hr', @level1type=N'TABLE', @level1name=N'Person',
           @level2type=N'COLUMN', @level2name=N'Name'",
    );
    let mut reader = MssqlReader::connect(&db.url).unwrap();
    assert_eq!(reader.dialect(), "mssql");
    let r = read_all(&mut reader);
    let o = obj(&r, "Person");
    assert_eq!(o.name, QualName::new(Some("hr"), "Person"));
    assert_eq!(o.comment.as_deref(), Some("People"));
    let t = table(&r, "Person");
    assert_eq!(t.primary_key, ["Id"]);
    let id = &t.columns["Id"];
    assert_eq!((id.ty.as_str(), id.bits), ("integer", Some(64)));
    assert!(id.identity && !id.nullable);
    assert_eq!(id.comment.as_deref(), Some("Surrogate key"));
    let name = &t.columns["Name"];
    assert_eq!((name.ty.as_str(), name.length), ("string", Some(40)));
    assert_eq!(name.native.as_deref(), Some("nvarchar(40)"));
    assert_eq!(name.comment, None);
    assert!(t.columns["Nick"].nullable);
}

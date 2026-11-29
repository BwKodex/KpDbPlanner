//! More of the SQL Server reader against a real SQL Server (set
//! KPDB_TEST_MSSQL_URL): constraints, unmodelled features, filters, batches,
//! cancellation and what "read-only" means on this engine.
mod common;

use common::mssql::{admin_url, TestDb};
use common::*;
use kpdb_core::import::model::*;
use kpdb_introspect::mssql_reader::MssqlReader;
use kpdb_introspect::{
    CancelToken, CatalogReader, Control, IntrospectError, Progress, ReadOptions,
};

#[test]
#[ignore = "needs KPDB_TEST_MSSQL_URL"]
fn constraints_actions_and_generated_names() {
    let db = TestDb::with(
        "CREATE TABLE P (Id int NOT NULL PRIMARY KEY, Code varchar(10) NOT NULL UNIQUE)
         GO
         CREATE TABLE C (Id int NOT NULL PRIMARY KEY, A int NULL, B int NULL, D int NULL,
           N int CHECK (N > 0),
           CONSTRAINT FK_Named FOREIGN KEY (A) REFERENCES P (Id) ON DELETE SET NULL ON UPDATE CASCADE,
           FOREIGN KEY (B) REFERENCES P (Id),
           CONSTRAINT UQ_Pair UNIQUE (A, B),
           CONSTRAINT CK_Named CHECK (D < 10))
         GO
         CREATE UNIQUE INDEX IX_C_D ON C (D)",
    );
    let r = read_all(&mut MssqlReader::connect(&db.url).unwrap());
    let p = table(&r, "P");
    // the PRIMARY KEY and UNIQUE the script left unnamed got server-made names
    assert_eq!(p.unique.len(), 1);
    assert_eq!(p.unique[0].name, None);
    let c = table(&r, "C");
    let names: Vec<Option<&str>> = c.foreign_keys.iter().map(|f| f.name.as_deref()).collect();
    assert!(
        names.contains(&Some("FK_Named")) && names.contains(&None),
        "{names:?}"
    );
    let named = c.foreign_keys.iter().find(|f| f.name.is_some()).unwrap();
    assert_eq!(named.on_delete.as_deref(), Some("set_null"));
    assert_eq!(named.on_update.as_deref(), Some("cascade"));
    assert_eq!(named.references, QualName::new(Some("dbo"), "P"));
    assert!(c
        .unique
        .iter()
        .any(|u| u.name.as_deref() == Some("UQ_Pair") && u.columns == ["A", "B"]));
    let ck: Vec<Option<&str>> = c.checks.iter().map(|k| k.name.as_deref()).collect();
    assert!(
        ck.contains(&Some("CK_Named")) && ck.contains(&None),
        "{ck:?}"
    );
    assert_eq!(c.indexes.len(), 1);
    assert!(c.indexes[0].unique && c.indexes[0].name.as_deref() == Some("IX_C_D"));
}

#[test]
#[ignore = "needs KPDB_TEST_MSSQL_URL"]
fn filters_batches_and_unmodelled_features_are_applied_and_reported() {
    let db = TestDb::with(
        "CREATE SCHEMA hr
         GO
         CREATE TABLE hr.Person (Id int PRIMARY KEY, Name nvarchar(50), Geo geography, Tag hierarchyid,
           Total AS (Id * 2), Alias AS (Id + 1) PERSISTED)
         GO
         CREATE INDEX IX_Name_Incl ON hr.Person (Name) INCLUDE (Id)
         GO
         CREATE INDEX IX_Filtered ON hr.Person (Name) WHERE Name IS NOT NULL
         GO
         CREATE TABLE hr.Audit_A (Id int)
         GO
         CREATE TABLE hr.Audit_B (Id int)
         GO
         CREATE TABLE dbo.Hist (Id int NOT NULL PRIMARY KEY CLUSTERED, S datetime2 GENERATED ALWAYS AS ROW START NOT NULL,
           E datetime2 GENERATED ALWAYS AS ROW END NOT NULL, PERIOD FOR SYSTEM_TIME (S, E))
           WITH (SYSTEM_VERSIONING = ON (HISTORY_TABLE = dbo.HistHistory))",
    );
    let opts = ReadOptions {
        exclude: vec!["hr.audit_*".into()],
        batch_size: 1,
        ..Default::default()
    };
    let mut progress = Vec::new();
    let cancel = CancelToken::new();
    let mut record = |p: &Progress| progress.push(p.clone());
    let mut ctl = Control {
        cancel: &cancel,
        progress: &mut record,
    };
    let r = MssqlReader::connect(&db.url)
        .unwrap()
        .read(&opts, &mut ctl)
        .unwrap();
    let names: Vec<String> = r.model.objects.iter().map(|o| o.name.display()).collect();
    // the history table of the temporal table is not listed
    assert_eq!(names, ["dbo.Hist", "hr.Person"]);
    assert_eq!(progress.first(), Some(&Progress::Listed { total: 2 }));
    assert_eq!(
        progress.last(),
        Some(&Progress::Reading { done: 2, total: 2 })
    );
    let notes: Vec<(&str, Option<&str>)> = r
        .diagnostics
        .iter()
        .map(|d| (d.code, d.id_path.as_deref()))
        .collect();
    for want in [
        ("KP1102", Some("hr.Person.Geo")),
        ("KP1102", Some("hr.Person.Tag")),
        ("KP1253", Some("hr.Person.Total")),
        ("KP1253", Some("hr.Person")),
        ("KP1253", Some("dbo.Hist")),
    ] {
        assert!(notes.contains(&want), "{want:?} in {notes:?}");
    }
    let messages: String = r.diagnostics.iter().map(|d| d.message.clone()).collect();
    for what in ["INCLUDE", "filtered", "system versioning"] {
        assert!(messages.contains(what), "{what} in {messages}");
    }
    let t = table(&r, "Person");
    assert!(t.columns["Alias"]
        .native
        .as_deref()
        .unwrap()
        .ends_with("PERSISTED"));
    assert!(t.columns["Total"]
        .native
        .as_deref()
        .unwrap()
        .starts_with("AS "));
    // INCLUDE columns are reported, the key columns import
    assert_eq!(t.indexes.len(), 1);
    assert_eq!(t.indexes[0].columns, ["Name"]);
}

#[test]
#[ignore = "needs KPDB_TEST_MSSQL_URL"]
fn types_defaults_sequences_and_views_read_like_the_ddl_reader() {
    let db = TestDb::with(
        "CREATE SEQUENCE dbo.S1
         GO
         CREATE SEQUENCE dbo.S2 AS int START WITH 10 INCREMENT BY -2 MINVALUE -50 MAXVALUE 100 CYCLE
         GO
         CREATE TYPE dbo.Email FROM nvarchar(100) NOT NULL
         GO
         CREATE TABLE dbo.T (Id int PRIMARY KEY DEFAULT (NEXT VALUE FOR dbo.S1),
           Mail dbo.Email, Note varchar(max), Bin varbinary(16), Price money, F float, R real,
           Born date, At time(3), Ofs datetimeoffset, Flag bit DEFAULT 1, Name nvarchar(10) DEFAULT N'x''y',
           Qty int DEFAULT (-5), Ratio decimal(5,2) DEFAULT 1.5)
         GO
         CREATE VIEW dbo.V AS SELECT t.Id FROM dbo.T AS t",
    );
    let r = read_all(&mut MssqlReader::connect(&db.url).unwrap());
    let c = &table(&r, "T").columns;
    // an alias type reads as its base type
    assert_eq!(
        (c["Mail"].ty.as_str(), c["Mail"].length),
        ("string", Some(100))
    );
    assert_eq!(c["Note"].native.as_deref(), Some("varchar(max)"));
    assert_eq!(
        (c["Bin"].ty.as_str(), c["Bin"].length),
        ("binary", Some(16))
    );
    assert_eq!(c["Price"].native.as_deref(), Some("money"));
    assert_eq!((c["F"].ty.as_str(), c["F"].bits), ("float", Some(64)));
    assert_eq!((c["R"].ty.as_str(), c["R"].bits), ("float", Some(32)));
    assert_eq!(c["Born"].ty, "date");
    assert_eq!(c["At"].native.as_deref(), Some("time(3)"));
    assert_eq!(c["Ofs"].ty, "datetime");
    assert_eq!(c["Flag"].default, Some(SourceDefault::Bool { value: true }));
    assert_eq!(
        c["Name"].default,
        Some(SourceDefault::Str {
            value: "x'y".into()
        })
    );
    assert_eq!(c["Qty"].default, Some(SourceDefault::Int { value: -5 }));
    assert_eq!(
        c["Ratio"].default,
        Some(SourceDefault::Float { value: 1.5 })
    );
    assert_eq!(
        c["Id"].default,
        Some(SourceDefault::Sequence {
            name: QualName::new(Some("dbo"), "S1")
        })
    );
    let seq = |n: &str| match &obj(&r, n).body {
        ObjectBody::Sequence {
            start,
            increment,
            min_value,
            max_value,
            cycle,
        } => (*start, *increment, *min_value, *max_value, *cycle),
        b => panic!("{b:?}"),
    };
    // (no START WITH written: SQL Server reports the lowest value; not kept)
    assert_eq!(seq("S1"), (None, Some(1), None, None, Some(false)));
    assert_eq!(
        seq("S2"),
        (Some(10), Some(-2), Some(-50), Some(100), Some(true))
    );
    match &obj(&r, "V").body {
        ObjectBody::View(v) => {
            assert_eq!(v.depends_on, [QualName::new(Some("dbo"), "T")]);
        }
        b => panic!("{b:?}"),
    }
}

#[test]
#[ignore = "needs KPDB_TEST_MSSQL_URL"]
fn a_cancelled_read_returns_nothing() {
    let db = TestDb::with("CREATE TABLE a (id int)\nGO\nCREATE TABLE b (id int)");
    let cancel = CancelToken::new();
    let c2 = cancel.clone();
    let mut stop = move |p: &Progress| {
        if matches!(p, Progress::Listed { .. }) {
            c2.cancel();
        }
    };
    let mut ctl = Control {
        cancel: &cancel,
        progress: &mut stop,
    };
    let e = MssqlReader::connect(&db.url)
        .unwrap()
        .read(&Default::default(), &mut ctl);
    assert_eq!(e.unwrap_err(), IntrospectError::Cancelled);
}

#[test]
#[ignore = "needs KPDB_TEST_MSSQL_URL"]
fn a_read_only_login_reads_and_cannot_write() {
    // SQL Server has no read-only session: the guard and the login are the
    // defence. Show the login half: a db_datareader login reads the whole
    // catalog it may see and the server refuses its writes.
    let db = TestDb::with("CREATE TABLE t (id int PRIMARY KEY)\nGO\nINSERT INTO t VALUES (1)");
    let login = format!("kpdb_ro_{}", db.name);
    common::mssql::run_batches(
        &admin_url(),
        &format!("CREATE LOGIN [{login}] WITH PASSWORD = 'Ro_Passw0rd!x', CHECK_POLICY = OFF"),
    );
    db.run(&format!(
        "CREATE USER [{login}] FOR LOGIN [{login}]\nGO\nALTER ROLE db_datareader ADD MEMBER [{login}]"
    ));
    let (base, query) = db.url.split_once('?').unwrap_or((db.url.as_str(), ""));
    let rest = base.split_once('@').unwrap().1;
    let url = format!("mssql://{login}:Ro_Passw0rd%21x@{rest}?{query}");
    let mut reader = MssqlReader::connect(&url).unwrap();
    let r = read_all(&mut reader);
    assert!(r.model.objects.iter().any(|o| o.name.name == "t"));
    let e = reader
        .try_write_for_test("INSERT INTO t VALUES (2)")
        .unwrap_err();
    assert!(e.to_string().to_lowercase().contains("denied"), "{e}");
    let _ = std::panic::catch_unwind(|| {
        common::mssql::run_batches(&admin_url(), &format!("DROP LOGIN [{login}]"))
    });
}

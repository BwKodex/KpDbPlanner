//! MSSQL (T-SQL) DDL reader: SQL text in, Source model and report out.
use kpdb_core::import::model::*;
use kpdb_core::import::{mssql, ReadResult, SqlFile};

fn read(sql: &str) -> ReadResult {
    mssql::read(&[SqlFile {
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

fn dbo(name: &str) -> QualName {
    QualName::new(Some("dbo"), name)
}

#[test]
fn ssms_style_create_table_maps_columns_types_and_keys() {
    let r = read(
        "SET ANSI_NULLS ON
GO
SET QUOTED_IDENTIFIER ON
GO
CREATE TABLE [dbo].[Customer](
    [Id] [int] IDENTITY(1,1) NOT NULL,
    [Email] [nvarchar](255) NOT NULL,
    [Bio] [nvarchar](max) NULL,
    [Credit] [decimal](12, 2) NOT NULL,
    [IsVip] [bit] NOT NULL CONSTRAINT [DF_Customer_IsVip] DEFAULT ((0)),
    [PublicId] [uniqueidentifier] NOT NULL DEFAULT (newid()),
    [Created] [datetime2](7) NOT NULL DEFAULT (sysutcdatetime()),
    [Stamp] [rowversion] NOT NULL,
    CONSTRAINT [PK_Customer] PRIMARY KEY CLUSTERED ([Id] ASC)
        WITH (PAD_INDEX = OFF, STATISTICS_NORECOMPUTE = OFF) ON [PRIMARY],
    CONSTRAINT [UQ_Customer_Email] UNIQUE NONCLUSTERED ([Email] ASC)
) ON [PRIMARY]
GO",
    );
    let errors: Vec<_> = r
        .diagnostics
        .iter()
        .filter(|d| d.code == "KP1100")
        .collect();
    assert!(errors.is_empty(), "{:?}", r.diagnostics);
    assert_eq!(r.model.objects[0].name, dbo("Customer"));
    let t = table(&r, "Customer");
    assert_eq!(t.primary_key, vec!["Id"]);
    assert_eq!(t.unique[0].name.as_deref(), Some("UQ_Customer_Email"));
    let id = &t.columns["Id"];
    assert_eq!(
        (id.ty.as_str(), id.bits, id.identity, id.nullable),
        ("integer", Some(32), true, false)
    );
    let email = &t.columns["Email"];
    assert_eq!((email.ty.as_str(), email.length), ("string", Some(255)));
    assert_eq!(email.native.as_deref(), Some("nvarchar(255)"));
    let bio = &t.columns["Bio"];
    assert_eq!(
        (bio.length, bio.native.as_deref()),
        (None, Some("nvarchar(max)"))
    );
    assert!(bio.nullable);
    assert_eq!(
        (t.columns["Credit"].precision, t.columns["Credit"].scale),
        (Some(12), Some(2))
    );
    let vip = &t.columns["IsVip"];
    assert_eq!(vip.ty, "boolean");
    assert_eq!(vip.default, Some(SourceDefault::Bool { value: false }));
    assert_eq!(t.columns["PublicId"].ty, "uuid");
    assert!(matches!(
        t.columns["PublicId"].default,
        Some(SourceDefault::Expression { .. })
    ));
    assert_eq!(t.columns["Created"].ty, "datetime");
    assert_eq!(t.columns["Stamp"].ty, "binary");
    assert_eq!(t.columns["Stamp"].native.as_deref(), Some("rowversion"));
}

#[test]
fn alter_table_foreign_keys_indexes_views_and_sequences() {
    let r = read(
        "CREATE TABLE [dbo].[Order]([Id] [int] NOT NULL, [CustomerId] [int] NOT NULL, [Total] [int] NULL,
            CONSTRAINT [PK_Order] PRIMARY KEY CLUSTERED ([Id] ASC))
GO
CREATE TABLE [dbo].[Customer]([Id] [int] NOT NULL, [Email] [varchar](100) NULL, [Flag] [bit] NOT NULL,
            CONSTRAINT [PK_Customer] PRIMARY KEY CLUSTERED ([Id] ASC))
GO
ALTER TABLE [dbo].[Order]  WITH CHECK ADD  CONSTRAINT [FK_Order_Customer] FOREIGN KEY([CustomerId])
REFERENCES [dbo].[Customer] ([Id])
ON DELETE CASCADE
GO
ALTER TABLE [dbo].[Order] CHECK CONSTRAINT [FK_Order_Customer]
GO
ALTER TABLE [dbo].[Order]  WITH CHECK ADD  CONSTRAINT [CK_Order_Total] CHECK  (([Total]>=(0)))
GO
CREATE UNIQUE NONCLUSTERED INDEX [IX_Customer_Email] ON [dbo].[Customer] ([Email] ASC)
WITH (PAD_INDEX = OFF) ON [PRIMARY]
GO
CREATE NONCLUSTERED INDEX [IX_Order_Customer] ON [dbo].[Order] ([CustomerId] ASC) INCLUDE ([Total])
GO
CREATE NONCLUSTERED INDEX [IX_Customer_Flag] ON [dbo].[Customer] ([Flag]) WHERE ([Flag]=(1))
GO
CREATE VIEW [dbo].[OpenOrders] AS SELECT o.Id, o.Total FROM dbo.[Order] o
GO
CREATE SEQUENCE [dbo].[TicketSeq] AS [bigint] START WITH 100 INCREMENT BY 5 MINVALUE 1 CYCLE
GO
CREATE TABLE [dbo].[Ticket]([N] [bigint] NOT NULL DEFAULT (NEXT VALUE FOR [dbo].[TicketSeq]))
GO",
    );
    let errors: Vec<_> = r
        .diagnostics
        .iter()
        .filter(|d| d.code == "KP1100")
        .collect();
    assert!(errors.is_empty(), "{:?}", r.diagnostics);
    let o = table(&r, "Order");
    let fk = &o.foreign_keys[0];
    assert_eq!(fk.name.as_deref(), Some("FK_Order_Customer"));
    assert_eq!(fk.references, dbo("Customer"));
    assert_eq!(fk.on_delete.as_deref(), Some("cascade"));
    assert_eq!(o.checks[0].name.as_deref(), Some("CK_Order_Total"));
    let c = table(&r, "Customer");
    assert_eq!(
        (c.indexes[0].name.as_deref(), c.indexes[0].unique),
        (Some("IX_Customer_Email"), true)
    );
    assert_eq!(
        c.indexes.len(),
        1,
        "the filtered index is reported, not imported"
    );
    assert_eq!(o.indexes[0].columns, vec!["CustomerId"]);
    match &r.model.find(&dbo("OpenOrders")).unwrap().body {
        ObjectBody::View(v) => assert_eq!(v.depends_on, vec![dbo("Order")]),
        b => panic!("{b:?}"),
    }
    assert!(matches!(
        r.model.find(&dbo("TicketSeq")).unwrap().body,
        ObjectBody::Sequence {
            start: Some(100),
            increment: Some(5),
            cycle: Some(true),
            ..
        }
    ));
    assert_eq!(
        table(&r, "Ticket").columns["N"].default,
        Some(SourceDefault::Sequence {
            name: dbo("TicketSeq")
        })
    );
}

#[test]
fn descriptions_become_comments_and_computed_columns_keep_their_definition() {
    let r = read(
        "CREATE TABLE [dbo].[T]([A] [int] NOT NULL, [B] AS ([A]+1) PERSISTED, [C] [int] NULL)
GO
EXEC sys.sp_addextendedproperty @name=N'MS_Description', @value=N'A table; it''s fine' , @level0type=N'SCHEMA',@level0name=N'dbo', @level1type=N'TABLE',@level1name=N'T'
GO
EXEC sys.sp_addextendedproperty @name=N'MS_Description', @value=N'Column C' , @level0type=N'SCHEMA',@level0name=N'dbo', @level1type=N'TABLE',@level1name=N'T', @level2type=N'COLUMN',@level2name=N'C'
GO",
    );
    let o = r.model.find(&dbo("T")).unwrap();
    assert_eq!(o.comment.as_deref(), Some("A table; it's fine"));
    let t = table(&r, "T");
    assert_eq!(t.columns["C"].comment.as_deref(), Some("Column C"));
    let b = &t.columns["B"];
    assert_eq!(b.native.as_deref(), Some("AS ([A]+1) PERSISTED"));
    assert!(r.diagnostics.iter().any(|d| d.code == "KP1201"));
    assert!(
        r.diagnostics
            .iter()
            .all(|d| d.code != "KP1100" && d.code != "KP1102"),
        "{:?}",
        r.diagnostics
    );
}

#[test]
fn unmodelled_features_are_listed_in_the_report() {
    let r = read(
        "USE [shop]
GO
CREATE TABLE [dbo].[A]([Id] [int] NOT NULL,
  CONSTRAINT [PK_A] PRIMARY KEY CLUSTERED ([Id]) WITH (PAD_INDEX = OFF, DATA_COMPRESSION = PAGE) ON [FG2]) ON [PRIMARY] TEXTIMAGE_ON [PRIMARY]
GO
CREATE NONCLUSTERED COLUMNSTORE INDEX [CS_A] ON [dbo].[A] ([Id])
GO
CREATE TRIGGER [dbo].[trg_A] ON [dbo].[A] AFTER INSERT AS
BEGIN
  SET NOCOUNT ON;
  UPDATE dbo.A SET Id = Id;
END
GO
CREATE PROCEDURE [dbo].[usp_A] AS SELECT 1
GO
GRANT SELECT ON [dbo].[A] TO [reader]
GO
CREATE USER [bob] FOR LOGIN [bob]
GO
CREATE TABLE [dbo].[B]([Id] [int] NOT NULL)
GO",
    );
    let msgs: Vec<String> = r
        .diagnostics
        .iter()
        .map(|d| format!("{} L{} {}", d.code, d.line.unwrap(), d.message))
        .collect();
    let has = |n: &str| msgs.iter().any(|m| m.contains(n));
    assert!(has("storage and index options (WITH (PAD_INDEX = OFF, DATA_COMPRESSION = PAGE), ON [FG2]) of table `[dbo].[A]`"), "{msgs:#?}");
    assert!(has("columnstore"), "{msgs:#?}");
    assert!(has("trigger `dbo.trg_A`"), "{msgs:#?}");
    assert!(has("stored procedure"), "{msgs:#?}");
    assert!(has("permissions (GRANT)"), "{msgs:#?}");
    assert!(has("permissions (CREATE USER)"), "{msgs:#?}");
    assert_eq!(msgs.len(), 6, "{msgs:#?}");
    // GO splits batches: the trigger body's `;` does not end the statement
    assert!(
        msgs.iter()
            .any(|m| m.contains("L8 ") && m.contains("trigger")),
        "{msgs:#?}"
    );
    assert!(r.model.find(&dbo("B")).is_some());
}

//! SQL Server reader: the `sys` catalog views of the database the URL names,
//! a batch of objects (by `object_id`) at a time.
//!
//! * Schemas are real: Objects carry their schema (`dbo`, `billing`), which
//!   the planner turns into top-level Groups.
//! * Descriptions are **extended properties**: the `MS_Description` property
//!   (the one SSMS and `sp_addextendedproperty` scripts use) of a table,
//!   view, sequence or column. Other properties are ignored.
//! * Types, defaults, checks and views go through the same hooks as the DDL
//!   reader (`kpdb_core::import::mssql`), so a live import and an import of
//!   the same schema as DDL give the same Project.
//! * SQL Server has **no read-only transaction mode**. The read-only
//!   guarantee is therefore: the statement guard ([`crate::readonly`], which
//!   also refuses `EXEC`, `OPENROWSET`, `WAITFOR`, ...), `ApplicationIntent=
//!   ReadOnly` on the connection (routes to a readable secondary where one
//!   exists; it does not stop writes on a primary), and a login that can
//!   only read. Use a read-only login.
//! * Not imported, and listed (KP1253): computed-column expressions' effect
//!   (the definition is kept as the native type), filtered, columnstore, XML
//!   and spatial indexes, INCLUDE columns, temporal tables' history. Triggers
//!   and procedures are not read at all.
//!
//! Needs SQL Server 2012 or newer (sequences); tested with SQL Server 2022.
//!
//! The URL is `mssql://user:password@host:port/database` (also `sqlserver://`),
//! with `?encrypt=off|on|required` and `?trust_server_certificate=true`;
//! user and password are percent-decoded. An ADO string
//! (`Server=tcp:host,1433;User Id=...;Password=...;Database=...`) is accepted
//! too.

use std::collections::{BTreeMap, HashMap};

use kpdb_core::import::model::*;
use kpdb_core::import::mssql as hooks;
use kpdb_core::import::{codes as import_codes, ReadResult};
use kpdb_core::Severity;
use tiberius::{AuthMethod, Client, Config, EncryptionLevel, Row};
use tokio::net::TcpStream;
use tokio::runtime::Runtime;
use tokio_util::compat::{Compat, TokioAsyncWriteCompatExt};

use crate::readonly::{check, Dialect};
use crate::{codes, diag, CatalogReader, Control, Filter, IntrospectError, Progress, ReadOptions};

pub const DIALECT: &str = "mssql";
const DEFAULT_SCHEMA: &str = "dbo";

pub struct MssqlReader {
    rt: Runtime,
    client: Client<Compat<TcpStream>>,
}

fn q(e: tiberius::error::Error) -> IntrospectError {
    IntrospectError::Query(e.to_string())
}

/// Percent-decode a URL component.
fn decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// A [`Config`] from a `mssql://` URL or an ADO string.
pub fn parse_location(location: &str) -> Result<Config, IntrospectError> {
    let bad = |m: String| IntrospectError::BadConnection(m);
    if location.contains(';') && !location.contains("://") {
        return Config::from_ado_string(location)
            .map_err(|e| bad(format!("not an ADO connection string: {e}")));
    }
    let rest = location
        .strip_prefix("mssql://")
        .or_else(|| location.strip_prefix("sqlserver://"))
        .ok_or_else(|| {
            bad("not a SQL Server URL: expected mssql://user:password@host:port/database".into())
        })?;
    let (authority_path, query) = rest.split_once('?').unwrap_or((rest, ""));
    let (authority, path) = authority_path
        .split_once('/')
        .unwrap_or((authority_path, ""));
    let (userinfo, hostport) = match authority.rsplit_once('@') {
        Some((u, h)) => (Some(u), h),
        None => (None, authority),
    };
    let (host, port) = match hostport.rsplit_once(':') {
        Some((h, p)) => (
            h,
            p.parse::<u16>()
                .map_err(|_| bad(format!("bad port `{p}` in the URL")))?,
        ),
        None => (hostport, 1433),
    };
    if host.is_empty() {
        return Err(bad("the URL names no host".into()));
    }
    let mut config = Config::new();
    config.host(host);
    config.port(port);
    if !path.is_empty() {
        config.database(decode(path));
    }
    match userinfo {
        Some(u) => {
            let (user, pass) = u.split_once(':').unwrap_or((u, ""));
            config.authentication(AuthMethod::sql_server(decode(user), decode(pass)));
        }
        None => {
            return Err(bad(
                "the URL names no user (mssql://user:password@host/db)".into()
            ))
        }
    }
    config.encryption(EncryptionLevel::Required);
    for kv in query.split('&').filter(|kv| !kv.is_empty()) {
        let (k, v) = kv.split_once('=').unwrap_or((kv, ""));
        match (k.to_lowercase().as_str(), v.to_lowercase().as_str()) {
            ("trust_server_certificate", "true" | "yes" | "1") => config.trust_cert(),
            ("encrypt", "off") => config.encryption(EncryptionLevel::Off),
            ("encrypt", "on") => config.encryption(EncryptionLevel::On),
            ("encrypt", "required") => config.encryption(EncryptionLevel::Required),
            ("encrypt", "not_supported") => config.encryption(EncryptionLevel::NotSupported),
            _ => {}
        }
    }
    Ok(config)
}

impl MssqlReader {
    pub fn connect(location: &str) -> Result<Self, IntrospectError> {
        let mut config = parse_location(location)?;
        config.application_name("kpdb");
        // routes to a readable secondary where there is one; see the module docs
        config.readonly(true);
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|e| IntrospectError::Connect(e.to_string()))?;
        let client = rt
            .block_on(async {
                let tcp = TcpStream::connect(config.get_addr()).await?;
                tcp.set_nodelay(true)?;
                Client::connect(config, tcp.compat_write())
                    .await
                    .map_err(std::io::Error::other)
            })
            .map_err(|e| IntrospectError::Connect(e.to_string()))?;
        let mut me = MssqlReader { rt, client };
        let v = me.rows("SELECT CAST(SERVERPROPERTY('ProductVersion') AS nvarchar(40))")?;
        let major: u32 = v
            .first()
            .and_then(|r| s(r, 0))
            .and_then(|v| v.split('.').next().and_then(|m| m.parse().ok()))
            .unwrap_or(0);
        if major < 11 {
            return Err(IntrospectError::Query(format!(
                "SQL Server 2012 or newer is required (server reports major version {major})"
            )));
        }
        Ok(me)
    }

    /// Run a read-only statement.
    fn rows(&mut self, sql: &str) -> Result<Vec<Row>, IntrospectError> {
        check(Dialect::Mssql, sql)?;
        self.rt
            .block_on(async {
                self.client
                    .simple_query(sql)
                    .await?
                    .into_first_result()
                    .await
            })
            .map_err(q)
    }

    /// Test hook: run a statement straight on the connection, past the
    /// guard. SQL Server has no read-only session, so this succeeds for a
    /// login that may write: the test uses it to show what the login, not
    /// the reader, must prevent.
    #[doc(hidden)]
    pub fn try_write_for_test(&mut self, sql: &str) -> Result<(), IntrospectError> {
        self.rt
            .block_on(async { self.client.simple_query(sql).await?.into_results().await })
            .map(|_| ())
            .map_err(q)
    }
}

fn s(r: &Row, i: usize) -> Option<String> {
    r.try_get::<&str, _>(i).ok().flatten().map(String::from)
}

/// An integer column of any width (`tinyint` .. `bigint`).
fn n(r: &Row, i: usize) -> Option<i64> {
    r.try_get::<i64, _>(i)
        .ok()
        .flatten()
        .or_else(|| r.try_get::<i32, _>(i).ok().flatten().map(i64::from))
        .or_else(|| r.try_get::<i16, _>(i).ok().flatten().map(i64::from))
        .or_else(|| r.try_get::<u8, _>(i).ok().flatten().map(i64::from))
}

/// `1, 2, 3` for use in `IN (...)`: object ids are integers the catalog
/// gave us, never text.
fn id_list(ids: &[i64]) -> String {
    ids.iter()
        .map(i64::to_string)
        .collect::<Vec<_>>()
        .join(", ")
}

struct Listed {
    id: i64,
    name: QualName,
    kind: String,
    comment: Option<String>,
    temporal: i64,
}

impl CatalogReader for MssqlReader {
    fn dialect(&self) -> &'static str {
        DIALECT
    }

    fn read(
        &mut self,
        opts: &ReadOptions,
        ctl: &mut Control<'_>,
    ) -> Result<ReadResult, IntrospectError> {
        let filter = Filter::new(&opts.include, &opts.exclude);
        let mut diagnostics = Vec::new();

        // 1. the listing: tables, views and sequences
        let mut listed: Vec<Listed> = Vec::new();
        for r in self.rows(
            "SELECT o.object_id, s.name, o.name, o.type, CAST(ep.value AS nvarchar(max)), \
                    ISNULL(t.temporal_type, 0) \
             FROM sys.objects o \
             JOIN sys.schemas s ON s.schema_id = o.schema_id \
             LEFT JOIN sys.tables t ON t.object_id = o.object_id \
             LEFT JOIN sys.extended_properties ep ON ep.class = 1 AND ep.major_id = o.object_id \
                  AND ep.minor_id = 0 AND ep.name = N'MS_Description' \
             WHERE o.type IN ('U', 'V', 'SO') AND o.is_ms_shipped = 0 \
             ORDER BY s.name, o.name",
        )? {
            let (Some(id), Some(schema), Some(name), Some(kind)) =
                (n(&r, 0), s(&r, 1), s(&r, 2), s(&r, 3))
            else {
                continue;
            };
            let name = QualName::new(Some(&schema), &name);
            let temporal = n(&r, 5).unwrap_or(0);
            if temporal == 1 || !filter.passes(&name) {
                // history tables of temporal tables are not listed
                continue;
            }
            listed.push(Listed {
                id,
                name,
                kind: kind.trim().to_string(),
                comment: s(&r, 4).filter(|c| !c.is_empty()),
                temporal,
            });
        }

        let total = listed.len();
        ctl.tick(Progress::Listed { total })?;
        ctl.tick(Progress::Reading { done: 0, total })?;

        let mut sequences: Vec<SourceObject> = Vec::new();
        let mut tables: Vec<SourceObject> = Vec::new();
        let mut views: Vec<SourceObject> = Vec::new();
        let mut done = 0;
        for batch in listed.chunks(opts.batch_size.max(1)) {
            let table_batch: Vec<&Listed> = batch.iter().filter(|l| l.kind == "U").collect();
            tables.extend(self.read_tables(&table_batch, &mut diagnostics)?);
            let view_batch: Vec<&Listed> = batch.iter().filter(|l| l.kind == "V").collect();
            views.extend(self.read_views(&view_batch, &mut diagnostics)?);
            let seq_batch: Vec<&Listed> = batch.iter().filter(|l| l.kind == "SO").collect();
            sequences.extend(self.read_sequences(&seq_batch)?);
            done += batch.len();
            ctl.tick(Progress::Reading { done, total })?;
        }

        let mut objects = sequences;
        objects.extend(tables);
        objects.extend(views);
        Ok(ReadResult {
            model: SourceModel { objects },
            diagnostics,
        })
    }
}

impl MssqlReader {
    fn read_sequences(&mut self, batch: &[&Listed]) -> Result<Vec<SourceObject>, IntrospectError> {
        if batch.is_empty() {
            return Ok(Vec::new());
        }
        let ids: Vec<i64> = batch.iter().map(|l| l.id).collect();
        let rows = self.rows(&format!(
            "SELECT sq.object_id, CAST(sq.start_value AS nvarchar(40)), CAST(sq.increment AS nvarchar(40)), \
                    CAST(sq.minimum_value AS nvarchar(40)), CAST(sq.maximum_value AS nvarchar(40)), \
                    CAST(sq.is_cycling AS bigint), ty.name \
             FROM sys.sequences sq JOIN sys.types ty ON ty.user_type_id = sq.system_type_id \
             WHERE sq.object_id IN ({})",
            id_list(&ids)
        ))?;
        let mut by_id: HashMap<i64, Vec<Row>> = HashMap::new();
        for r in rows {
            if let Some(id) = n(&r, 0) {
                by_id.entry(id).or_default().push(r);
            }
        }
        let mut out = Vec::new();
        for l in batch {
            let Some(r) = by_id.get(&l.id).and_then(|v| v.first()) else {
                continue;
            };
            let num = |i: usize| s(r, i).and_then(|v| v.trim().parse::<i64>().ok());
            let (start, inc, min, max) = (num(1), num(2), num(3), num(4));
            // SQL Server always reports bounds; the DDL reader only knows
            // the ones that were written, so leave the type's own unset
            let (type_min, type_max) = match s(r, 6).as_deref() {
                Some("tinyint") => (0, 255),
                Some("smallint") => (-32768, 32767),
                Some("int") => (i64::from(i32::MIN), i64::from(i32::MAX)),
                _ => (i64::MIN, i64::MAX),
            };
            let up = inc.unwrap_or(1) > 0;
            let (default_min, default_max) = if up {
                (type_min, type_max)
            } else {
                (type_min, -1)
            };
            // an unwritten START WITH is the lowest value (highest, counting down)
            let default_start = if up {
                default_min
            } else {
                max.unwrap_or(default_max)
            };
            out.push(SourceObject {
                name: l.name.clone(),
                comment: l.comment.clone(),
                body: ObjectBody::Sequence {
                    start: start.filter(|v| *v != default_start),
                    increment: inc,
                    min_value: min.filter(|m| *m != default_min),
                    max_value: max.filter(|m| *m != default_max),
                    cycle: Some(n(r, 5) == Some(1)),
                },
            });
        }
        Ok(out)
    }

    fn read_views(
        &mut self,
        batch: &[&Listed],
        diagnostics: &mut Vec<kpdb_core::Diagnostic>,
    ) -> Result<Vec<SourceObject>, IntrospectError> {
        if batch.is_empty() {
            return Ok(Vec::new());
        }
        let ids: Vec<i64> = batch.iter().map(|l| l.id).collect();
        let mut defs: HashMap<i64, String> = HashMap::new();
        for r in self.rows(&format!(
            "SELECT m.object_id, m.definition FROM sys.sql_modules m WHERE m.object_id IN ({})",
            id_list(&ids)
        ))? {
            if let (Some(id), Some(d)) = (n(&r, 0), s(&r, 1)) {
                defs.insert(id, d);
            }
        }
        let mut out = Vec::new();
        for l in batch {
            let schema = l.name.schema.as_deref().unwrap_or(DEFAULT_SCHEMA);
            let body = match defs.get(&l.id) {
                Some(text) => match hooks::view_from_text(text, schema) {
                    Some(v) => v,
                    None => {
                        diagnostics.push(diag(
                            Severity::Warning,
                            codes::NOT_IMPORTED,
                            format!(
                                "the definition of view `{}` could not be parsed; its dependencies are not imported",
                                l.name.display()
                            ),
                            Some(l.name.display()),
                        ));
                        SourceView {
                            definition: Some(text.clone()),
                            depends_on: Vec::new(),
                        }
                    }
                },
                None => {
                    diagnostics.push(diag(
                        Severity::Warning,
                        codes::NOT_IMPORTED,
                        format!(
                            "view `{}` has no readable definition (encrypted, or no VIEW DEFINITION permission)",
                            l.name.display()
                        ),
                        Some(l.name.display()),
                    ));
                    SourceView::default()
                }
            };
            out.push(SourceObject {
                name: l.name.clone(),
                comment: l.comment.clone(),
                body: ObjectBody::View(body),
            });
        }
        Ok(out)
    }

    fn read_tables(
        &mut self,
        batch: &[&Listed],
        diagnostics: &mut Vec<kpdb_core::Diagnostic>,
    ) -> Result<Vec<SourceObject>, IntrospectError> {
        if batch.is_empty() {
            return Ok(Vec::new());
        }
        let ids: Vec<i64> = batch.iter().map(|l| l.id).collect();
        let list = id_list(&ids);
        let names: HashMap<i64, &Listed> = batch.iter().map(|l| (l.id, *l)).collect();
        let mut tables: HashMap<i64, SourceTable> =
            ids.iter().map(|i| (*i, SourceTable::default())).collect();

        for l in batch.iter().filter(|l| l.temporal == 2) {
            diagnostics.push(diag(
                Severity::Warning,
                codes::NOT_IMPORTED,
                format!(
                    "system versioning of table `{}` is not imported (the model cannot express it)",
                    l.name.display()
                ),
                Some(l.name.display()),
            ));
        }

        // columns
        for r in self.rows(&format!(
            "SELECT c.object_id, c.name, COALESCE(bt.name, ty.name), CAST(c.max_length AS bigint), \
                    CAST(c.precision AS bigint), CAST(c.scale AS bigint), CAST(c.is_nullable AS bigint), \
                    CAST(c.is_identity AS bigint), cc.definition, CAST(ISNULL(cc.is_persisted, 0) AS bigint), \
                    dc.definition, CAST(ep.value AS nvarchar(max)) \
             FROM sys.columns c \
             JOIN sys.types ty ON ty.user_type_id = c.user_type_id \
             LEFT JOIN sys.types bt ON bt.user_type_id = c.system_type_id AND ty.is_assembly_type = 0 \
             LEFT JOIN sys.computed_columns cc ON cc.object_id = c.object_id AND cc.column_id = c.column_id \
             LEFT JOIN sys.default_constraints dc ON dc.parent_object_id = c.object_id \
                  AND dc.parent_column_id = c.column_id \
             LEFT JOIN sys.extended_properties ep ON ep.class = 1 AND ep.major_id = c.object_id \
                  AND ep.minor_id = c.column_id AND ep.name = N'MS_Description' \
             WHERE c.object_id IN ({list}) ORDER BY c.object_id, c.column_id"
        ))? {
            let (Some(oid), Some(name), Some(ty)) = (n(&r, 0), s(&r, 1), s(&r, 2)) else {
                continue;
            };
            let c = ColRow {
                type_text: type_text(
                    &ty,
                    n(&r, 3).unwrap_or(0),
                    n(&r, 4).unwrap_or(0),
                    n(&r, 5).unwrap_or(0),
                ),
                nullable: n(&r, 6) == Some(1),
                identity: n(&r, 7) == Some(1),
                computed: s(&r, 8),
                persisted: n(&r, 9) == Some(1),
                default: s(&r, 10),
                comment: s(&r, 11).filter(|c| !c.is_empty()),
                name,
            };
            let table = &names[&oid].name;
            let (col, notes) = column(&c, table);
            diagnostics.extend(notes);
            tables
                .get_mut(&oid)
                .expect("listed")
                .columns
                .insert(c.name, col);
        }

        // indexes, primary and unique keys
        #[derive(Default)]
        struct Ix {
            name: String,
            primary: bool,
            unique_constraint: bool,
            unique: bool,
            filtered: bool,
            kind: i64,
            keys: Vec<String>,
            included: Vec<String>,
        }
        let mut ixs: BTreeMap<(i64, i64), Ix> = BTreeMap::new();
        for r in self.rows(&format!(
            "SELECT i.object_id, i.index_id, i.name, CAST(i.is_primary_key AS bigint), \
                    CAST(i.is_unique_constraint AS bigint), CAST(i.is_unique AS bigint), \
                    CAST(i.has_filter AS bigint), CAST(i.type AS bigint), \
                    CAST(ic.is_included_column AS bigint), c.name \
             FROM sys.indexes i \
             JOIN sys.index_columns ic ON ic.object_id = i.object_id AND ic.index_id = i.index_id \
             JOIN sys.columns c ON c.object_id = ic.object_id AND c.column_id = ic.column_id \
             WHERE i.object_id IN ({list}) AND i.type > 0 \
             ORDER BY i.object_id, i.index_id, ic.key_ordinal, ic.index_column_id"
        ))? {
            let (Some(oid), Some(id)) = (n(&r, 0), n(&r, 1)) else {
                continue;
            };
            let ix = ixs.entry((oid, id)).or_default();
            ix.name = s(&r, 2).unwrap_or_default();
            ix.primary = n(&r, 3) == Some(1);
            ix.unique_constraint = n(&r, 4) == Some(1);
            ix.unique = n(&r, 5) == Some(1);
            ix.filtered = n(&r, 6) == Some(1);
            ix.kind = n(&r, 7).unwrap_or(0);
            let col = s(&r, 9).unwrap_or_default();
            if n(&r, 8) == Some(1) {
                ix.included.push(col);
            } else {
                ix.keys.push(col);
            }
        }
        for ((oid, _), ix) in ixs {
            let t = tables.get_mut(&oid).expect("listed");
            let table = &names[&oid].name;
            let label = format!("`{}`", ix.name);
            let skip = |what: String| {
                diag(
                    Severity::Warning,
                    codes::NOT_IMPORTED,
                    format!("{what}: not imported (the model cannot express it)"),
                    Some(table.display()),
                )
            };
            if ix.primary {
                t.primary_key = ix.keys;
                continue;
            }
            if !matches!(ix.kind, 1 | 2) {
                diagnostics.push(skip(format!(
                    "engine-specific index {label} (columnstore, XML, spatial or hash)"
                )));
                continue;
            }
            if ix.filtered {
                diagnostics.push(skip(format!("expression or filtered index {label}")));
                continue;
            }
            if !ix.included.is_empty() {
                diagnostics.push(skip(format!("the INCLUDE columns of index {label}")));
            }
            if ix.unique_constraint {
                t.unique.push(SourceUnique {
                    name: (!generated_name(&ix.name, "UQ")).then_some(ix.name),
                    columns: ix.keys,
                });
            } else {
                t.indexes.push(SourceIndex {
                    name: Some(ix.name),
                    columns: ix.keys,
                    unique: ix.unique,
                });
            }
        }

        // foreign keys
        struct Fk {
            columns: Vec<String>,
            references: QualName,
            ref_columns: Vec<String>,
            delete: i64,
            update: i64,
        }
        let mut fks: BTreeMap<(i64, String), Fk> = BTreeMap::new();
        for r in self.rows(&format!(
            "SELECT f.parent_object_id, f.name, pc.name, rs.name, ro.name, rc.name, \
                    CAST(f.delete_referential_action AS bigint), CAST(f.update_referential_action AS bigint) \
             FROM sys.foreign_keys f \
             JOIN sys.foreign_key_columns fc ON fc.constraint_object_id = f.object_id \
             JOIN sys.columns pc ON pc.object_id = fc.parent_object_id AND pc.column_id = fc.parent_column_id \
             JOIN sys.objects ro ON ro.object_id = fc.referenced_object_id \
             JOIN sys.schemas rs ON rs.schema_id = ro.schema_id \
             JOIN sys.columns rc ON rc.object_id = fc.referenced_object_id AND rc.column_id = fc.referenced_column_id \
             WHERE f.parent_object_id IN ({list}) \
             ORDER BY f.parent_object_id, f.name, fc.constraint_column_id"
        ))? {
            let (Some(oid), Some(name), Some(col)) = (n(&r, 0), s(&r, 1), s(&r, 2)) else {
                continue;
            };
            let fk = fks.entry((oid, name)).or_insert_with(|| Fk {
                columns: Vec::new(),
                references: QualName::new(s(&r, 3).as_deref(), &s(&r, 4).unwrap_or_default()),
                ref_columns: Vec::new(),
                delete: n(&r, 6).unwrap_or(0),
                update: n(&r, 7).unwrap_or(0),
            });
            fk.columns.push(col);
            fk.ref_columns.extend(s(&r, 5));
        }
        for ((oid, name), fk) in fks {
            tables
                .get_mut(&oid)
                .expect("listed")
                .foreign_keys
                .push(SourceForeignKey {
                    name: (!generated_name(&name, "FK")).then_some(name),
                    columns: fk.columns,
                    references: fk.references,
                    references_columns: fk.ref_columns,
                    on_delete: action(fk.delete),
                    on_update: action(fk.update),
                });
        }

        // check constraints
        for r in self.rows(&format!(
            "SELECT parent_object_id, name, definition FROM sys.check_constraints \
             WHERE parent_object_id IN ({list}) ORDER BY parent_object_id, name"
        ))? {
            let (Some(oid), Some(name), Some(def)) = (n(&r, 0), s(&r, 1), s(&r, 2)) else {
                continue;
            };
            tables
                .get_mut(&oid)
                .expect("listed")
                .checks
                .push(SourceCheck {
                    name: (!generated_name(&name, "CK")).then_some(name),
                    expression: hooks::check_expression(&def),
                });
        }

        Ok(batch
            .iter()
            .map(|l| SourceObject {
                name: l.name.clone(),
                comment: l.comment.clone(),
                body: ObjectBody::Table(tables.remove(&l.id).expect("listed")),
            })
            .collect())
    }
}

/// The name SQL Server gave a constraint written without one:
/// `<prefix>__<table>__<column>__<hex digits>` (8 on old servers, 16 on
/// new ones).
fn generated_name(name: &str, prefix: &str) -> bool {
    let Some(rest) = name.strip_prefix(prefix).and_then(|r| r.strip_prefix("__")) else {
        return false;
    };
    match rest.rsplit_once("__") {
        Some((_, hex)) => hex.len() >= 8 && hex.chars().all(|c| c.is_ascii_hexdigit()),
        None => false,
    }
}

struct ColRow {
    name: String,
    type_text: String,
    nullable: bool,
    identity: bool,
    computed: Option<String>,
    persisted: bool,
    default: Option<String>,
    comment: Option<String>,
}

/// The type as a script would write it: `nvarchar(255)`, `decimal(12,2)`.
fn type_text(name: &str, max_length: i64, precision: i64, scale: i64) -> String {
    let len = |bytes_per_char: i64| {
        if max_length < 0 {
            "max".to_string()
        } else {
            (max_length / bytes_per_char).to_string()
        }
    };
    match name {
        "char" | "varchar" | "binary" | "varbinary" => format!("{name}({})", len(1)),
        "nchar" | "nvarchar" => format!("{name}({})", len(2)),
        "decimal" | "numeric" => format!("{name}({precision},{scale})"),
        "datetime2" | "time" | "datetimeoffset" => format!("{name}({scale})"),
        "float" => format!("float({precision})"),
        _ => name.to_string(),
    }
}

fn column(c: &ColRow, table: &QualName) -> (SourceColumn, Vec<kpdb_core::Diagnostic>) {
    let id_path = format!("{}.{}", table.display(), c.name);
    let mut notes = Vec::new();
    let mut col = SourceColumn::new("string");
    let mapped = hooks::apply_native_type(&c.type_text, &mut col);
    col.nullable = c.nullable;
    col.comment = c.comment.clone();
    if let Some(def) = &c.computed {
        // as the DDL reader does: a string whose native option holds the
        // definition
        col = SourceColumn {
            native: Some(format!(
                "AS {def}{}",
                if c.persisted { " PERSISTED" } else { "" }
            )),
            nullable: c.nullable,
            comment: c.comment.clone(),
            ..SourceColumn::new("string")
        };
        notes.push(diag(
            Severity::Warning,
            codes::NOT_IMPORTED,
            "a computed column's expression is kept only as its native type (the model cannot express it)"
                .into(),
            Some(id_path),
        ));
        return (col, notes);
    }
    if mapped.unknown {
        notes.push(diag(
            Severity::Warning,
            import_codes::UNKNOWN_TYPE,
            format!(
                "type `{}` is not modelled; imported as a string with the native type",
                c.type_text
            ),
            Some(id_path),
        ));
    }
    if let Some(text) = &c.default {
        col.default =
            Some(sequence_default(text).unwrap_or_else(|| hooks::default_from_text(text, &col.ty)));
    }
    if c.identity {
        col.identity = true;
        col.nullable = false;
    }
    (col, notes)
}

/// `(NEXT VALUE FOR [dbo].[Seq])`: a draw from a sequence.
fn sequence_default(text: &str) -> Option<SourceDefault> {
    let mut t = text.trim();
    while t.starts_with('(') && t.ends_with(')') {
        t = t[1..t.len() - 1].trim();
    }
    let rest = t
        .get(.."next value for ".len())
        .filter(|p| p.eq_ignore_ascii_case("next value for "))
        .map(|_| &t["next value for ".len()..])?;
    let parts: Vec<&str> = rest
        .split('.')
        .map(|p| p.trim().trim_matches(['[', ']', '"']))
        .collect();
    let name = match parts.as_slice() {
        [n] => QualName::new(Some(DEFAULT_SCHEMA), n),
        [.., s, n] => QualName::new(Some(s), n),
        [] => return None,
    };
    Some(SourceDefault::Sequence { name })
}

fn action(code: i64) -> Option<String> {
    match code {
        1 => Some("cascade".into()),
        2 => Some("set_null".into()),
        3 => Some("set_default".into()),
        _ => None, // 0: NO ACTION, the default
    }
}

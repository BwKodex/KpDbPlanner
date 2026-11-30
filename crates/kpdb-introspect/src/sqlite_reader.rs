//! SQLite reader: `sqlite_schema` and the table-valued `pragma_*` functions.
//!
//! Where SQLite's catalog has no answer, the reader falls back to parsing
//! the `CREATE` text SQLite stores, and says so in the doc comments below:
//! * check constraints and view definitions come from the stored `sql`;
//! * view dependencies come from parsing that `SELECT` (SQLite records none);
//! * SQLite has no comment metadata, so imported objects have no comments;
//! * constraint names are not kept by SQLite (except index names), so
//!   unique and foreign-key constraints come back unnamed.

use std::collections::HashMap;
use std::ops::ControlFlow;
use std::path::Path;

use kpdb_core::import::model::*;
use kpdb_core::import::{codes as import_codes, ReadResult};
use kpdb_core::Severity;
use rusqlite::{Connection, OpenFlags, Params, Row};
use sqlparser::ast::{ColumnOption, Statement, TableConstraint};
use sqlparser::dialect::SQLiteDialect;
use sqlparser::parser::Parser;

use crate::readonly::{check, Dialect};
use crate::{codes, diag, CatalogReader, Control, Filter, IntrospectError, Progress, ReadOptions};

pub const DIALECT: &str = "sqlite";

pub struct SqliteReader {
    conn: Connection,
}

fn q(e: rusqlite::Error) -> IntrospectError {
    IntrospectError::Query(e.to_string())
}

impl SqliteReader {
    /// Open a database file read-only.
    pub fn open(path: &Path) -> Result<Self, IntrospectError> {
        let conn = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .map_err(|e| IntrospectError::Connect(format!("{}: {e}", path.display())))?;
        // Belt and braces: even a statement that slipped past the guard
        // cannot write.
        conn.execute_batch("PRAGMA query_only = ON")
            .map_err(|e| IntrospectError::Connect(e.to_string()))?;
        Ok(SqliteReader { conn })
    }

    /// Test hook: try a write straight on the handle, past the guard, to
    /// prove the connection itself refuses.
    #[doc(hidden)]
    pub fn try_write_for_test(&self) -> Result<(), IntrospectError> {
        self.conn
            .execute_batch("CREATE TABLE kpdb_probe (x)")
            .map_err(q)
    }

    /// Run a read-only statement and map its rows.
    fn rows<T>(
        &self,
        sql: &str,
        params: impl Params,
        f: impl FnMut(&Row<'_>) -> rusqlite::Result<T>,
    ) -> Result<Vec<T>, IntrospectError> {
        check(Dialect::Sqlite, sql)?;
        let mut st = self.conn.prepare_cached(sql).map_err(q)?;
        let out = st
            .query_map(params, f)
            .map_err(q)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(q)?;
        Ok(out)
    }
}

struct Listed {
    name: String,
    kind: String,
    sql: Option<String>,
}

impl CatalogReader for SqliteReader {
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
        let sql_of: HashMap<String, Option<String>> = self
            .rows(
                "SELECT name, sql FROM sqlite_schema WHERE type IN ('table', 'view')",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?
            .into_iter()
            .collect();
        let listed: Vec<Listed> = self
            .rows(
                "SELECT name, type FROM pragma_table_list \
                 WHERE schema = 'main' AND substr(name, 1, 7) <> 'sqlite_' ORDER BY name",
                [],
                |r| {
                    Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
                },
            )?
            .into_iter()
            .filter_map(|(name, kind)| {
                let sql = sql_of.get(&name).cloned().flatten();
                match kind.as_str() {
                    "table" | "view" => Some(Listed { name, kind, sql }),
                    "virtual" => {
                        diagnostics.push(diag(
                            Severity::Warning,
                            codes::NOT_IMPORTED,
                            format!("virtual table `{name}` is not imported (the model cannot express it)"),
                            Some(name),
                        ));
                        None
                    }
                    _ => None, // shadow tables belong to a virtual table
                }
            })
            .filter(|l| filter.passes(&QualName::new(None, &l.name)))
            .collect();
        let total = listed.len();
        ctl.tick(Progress::Listed { total })?;

        // Names as SQLite spells them, for resolving case-insensitive
        // references in view bodies.
        let actual: HashMap<String, String> = listed
            .iter()
            .map(|l| (l.name.to_lowercase(), l.name.clone()))
            .collect();

        let mut objects = Vec::with_capacity(total);
        let mut done = 0;
        for batch in listed.chunks(opts.batch_size.max(1)) {
            for l in batch {
                let body = if l.kind == "view" {
                    view(l, &actual)
                } else {
                    ObjectBody::Table(self.table(l, &mut diagnostics)?)
                };
                objects.push(SourceObject {
                    name: QualName::new(None, &l.name),
                    comment: None,
                    body,
                });
            }
            done += batch.len();
            ctl.tick(Progress::Reading { done, total })?;
        }
        Ok(ReadResult {
            model: SourceModel { objects },
            diagnostics,
        })
    }
}

impl SqliteReader {
    fn table(
        &self,
        l: &Listed,
        diagnostics: &mut Vec<kpdb_core::Diagnostic>,
    ) -> Result<SourceTable, IntrospectError> {
        let name = l.name.as_str();
        let mut t = SourceTable::default();
        let cols = self.rows(
            "SELECT name, type, \"notnull\", dflt_value, pk, hidden FROM pragma_table_xinfo(?1)",
            [name],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, Option<String>>(1)?.unwrap_or_default(),
                    r.get::<_, i64>(2)? != 0,
                    r.get::<_, Option<String>>(3)?,
                    r.get::<_, i64>(4)?,
                    r.get::<_, i64>(5)?,
                ))
            },
        )?;
        let mut pk: Vec<(i64, String)> = Vec::new();
        for (cname, decl, notnull, dflt, pkpos, hidden) in &cols {
            if *hidden == 1 {
                continue; // hidden column of a virtual table
            }
            let (mut c, unknown) = map_type(decl);
            if unknown {
                diagnostics.push(diag(
                    Severity::Warning,
                    import_codes::UNKNOWN_TYPE,
                    format!(
                        "type `{decl}` is not modelled; imported as a string with the native type"
                    ),
                    Some(format!("{name}.{cname}")),
                ));
            }
            if *hidden >= 2 {
                diagnostics.push(diag(
                    Severity::Warning,
                    codes::NOT_IMPORTED,
                    "a generated column's expression is not imported (the model cannot express it)"
                        .into(),
                    Some(format!("{name}.{cname}")),
                ));
            }
            c.nullable = !notnull && *pkpos == 0;
            if let Some(d) = dflt {
                c.default = default(d, &c.ty);
            }
            if *pkpos > 0 {
                pk.push((*pkpos, cname.clone()));
            }
            t.columns.insert(cname.clone(), c);
        }
        pk.sort();
        t.primary_key = pk.into_iter().map(|(_, n)| n).collect();
        if let [only] = t.primary_key.as_slice() {
            // an INTEGER PRIMARY KEY is the rowid: SQLite generates it
            if let Some(c) = t.columns.get_mut(only) {
                let decl = cols
                    .iter()
                    .find(|x| &x.0 == only)
                    .map(|x| x.1.to_lowercase());
                if decl.as_deref() == Some("integer") {
                    c.identity = true;
                }
            }
        }

        // foreign keys: one row per column, grouped by constraint id
        let fk_rows = self.rows(
            "SELECT id, \"table\", \"from\", \"to\", on_update, on_delete \
             FROM pragma_foreign_key_list(?1) ORDER BY id DESC, seq",
            [name],
            |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, Option<String>>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, String>(5)?,
                ))
            },
        )?;
        let mut last = None;
        for (id, target, from, to, on_update, on_delete) in fk_rows {
            if last != Some(id) {
                t.foreign_keys.push(SourceForeignKey {
                    name: None,
                    columns: Vec::new(),
                    references: QualName::new(None, &target),
                    references_columns: Vec::new(),
                    on_delete: action(&on_delete),
                    on_update: action(&on_update),
                });
                last = Some(id);
            }
            let fk = t.foreign_keys.last_mut().expect("just pushed");
            fk.columns.push(from);
            if let Some(to) = to {
                fk.references_columns.push(to);
            }
        }

        // indexes and unique constraints
        let idx = self.rows(
            "SELECT name, \"unique\", origin, partial FROM pragma_index_list(?1) ORDER BY seq DESC",
            [name],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, i64>(1)? != 0,
                    r.get::<_, String>(2)?,
                    r.get::<_, i64>(3)? != 0,
                ))
            },
        )?;
        for (iname, unique, origin, partial) in idx {
            if origin == "pk" {
                continue;
            }
            let columns: Vec<Option<String>> = self.rows(
                "SELECT name FROM pragma_index_xinfo(?1) WHERE key = 1 ORDER BY seqno",
                [iname.as_str()],
                |r| r.get::<_, Option<String>>(0),
            )?;
            let columns: Option<Vec<String>> = columns.into_iter().collect();
            let (Some(columns), false) = (columns, partial) else {
                diagnostics.push(diag(
                    Severity::Warning,
                    codes::NOT_IMPORTED,
                    format!("an expression or partial index `{iname}` is not imported (the model cannot express it)"),
                    Some(name.to_string()),
                ));
                continue;
            };
            if origin == "u" {
                t.unique.push(SourceUnique {
                    name: None,
                    columns,
                });
            } else {
                t.indexes.push(SourceIndex {
                    name: Some(iname),
                    columns,
                    unique,
                });
            }
        }

        // checks: not in the catalog, only in the stored CREATE text
        if let Some(Ok(stmts)) = l
            .sql
            .as_deref()
            .map(|s| Parser::parse_sql(&SQLiteDialect {}, s))
        {
            for st in stmts {
                if let Statement::CreateTable(ct) = st {
                    for c in &ct.columns {
                        for o in &c.options {
                            if let ColumnOption::Check(k) = &o.option {
                                t.checks.push(SourceCheck {
                                    name: k.name.as_ref().map(|n| n.value.clone()),
                                    expression: k.expr.to_string(),
                                });
                            }
                        }
                    }
                    for c in &ct.constraints {
                        if let TableConstraint::Check(k) = c {
                            t.checks.push(SourceCheck {
                                name: k.name.as_ref().map(|n| n.value.clone()),
                                expression: k.expr.to_string(),
                            });
                        }
                    }
                }
            }
        }
        Ok(t)
    }
}

/// A view: its `SELECT` and the relations it reads (parsed from the stored
/// text; SQLite keeps no dependency catalog).
fn view(l: &Listed, actual: &HashMap<String, String>) -> ObjectBody {
    let mut v = SourceView::default();
    if let Some(Ok(stmts)) = l
        .sql
        .as_deref()
        .map(|s| Parser::parse_sql(&SQLiteDialect {}, s))
    {
        for st in stmts {
            if let Statement::CreateView(cv) = st {
                v.definition = Some(cv.query.to_string());
                let _ = sqlparser::ast::visit_relations(&*cv.query, |n| {
                    let parts: Vec<&str> =
                        n.0.iter()
                            .filter_map(|p| p.as_ident())
                            .map(|i| i.value.as_str())
                            .collect();
                    if let Some(last) = parts.last() {
                        let name = actual
                            .get(&last.to_lowercase())
                            .cloned()
                            .unwrap_or_else(|| last.to_string());
                        let q = QualName::new(None, &name);
                        if !v.depends_on.contains(&q) {
                            v.depends_on.push(q);
                        }
                    }
                    ControlFlow::<()>::Continue(())
                });
            }
        }
    }
    ObjectBody::View(v)
}

/// A referential action as the Project names it; `NO ACTION` is SQLite's
/// default and is left unset.
fn action(a: &str) -> Option<String> {
    match a.to_uppercase().as_str() {
        "CASCADE" => Some("cascade".into()),
        "RESTRICT" => Some("restrict".into()),
        "SET NULL" => Some("set_null".into()),
        "SET DEFAULT" => Some("set_default".into()),
        _ => None,
    }
}

fn default(text: &str, ty: &str) -> Option<SourceDefault> {
    let t = text.trim();
    if t.eq_ignore_ascii_case("null") {
        return None;
    }
    if t.eq_ignore_ascii_case("true") || t.eq_ignore_ascii_case("false") {
        return Some(SourceDefault::Bool {
            value: t.eq_ignore_ascii_case("true"),
        });
    }
    if let Ok(i) = t.parse::<i64>() {
        return Some(match (ty, i) {
            ("boolean", 0 | 1) => SourceDefault::Bool { value: i == 1 },
            _ => SourceDefault::Int { value: i },
        });
    }
    if let Ok(f) = t.parse::<f64>() {
        return Some(SourceDefault::Float { value: f });
    }
    if t.len() >= 2 && t.starts_with('\'') && t.ends_with('\'') && !t[1..t.len() - 1].contains("''")
    {
        return Some(SourceDefault::Str {
            value: t[1..t.len() - 1].to_string(),
        });
    }
    if t.len() >= 2 && t.starts_with('\'') && t.ends_with('\'') {
        return Some(SourceDefault::Str {
            value: t[1..t.len() - 1].replace("''", "'"),
        });
    }
    Some(SourceDefault::Expression {
        text: t.to_string(),
    })
}

/// Map a declared type to a Logical type. The second value is true when the
/// type is not modelled (the column is a string with the native type).
fn map_type(decl: &str) -> (SourceColumn, bool) {
    let lower = decl.trim().to_lowercase();
    let (base, args): (String, Vec<u32>) = match lower.split_once('(') {
        Some((b, rest)) => {
            let inside = rest.split(')').next().unwrap_or_default();
            (
                b.trim().to_string(),
                inside
                    .split(',')
                    .filter_map(|a| a.trim().parse().ok())
                    .collect(),
            )
        }
        None => (lower.clone(), Vec::new()),
    };
    let mut c = SourceColumn::new("string");
    let base = base.as_str();
    match base {
        "boolean" | "bool" => c.ty = "boolean".into(),
        "integer" | "bigint" | "int8" => {
            c.ty = "integer".into();
            c.bits = Some(64);
        }
        "int" | "int4" | "mediumint" => {
            c.ty = "integer".into();
            c.bits = Some(32);
        }
        "smallint" | "int2" => {
            c.ty = "integer".into();
            c.bits = Some(16);
        }
        "numeric" | "decimal" => {
            c.ty = "decimal".into();
            c.precision = args.first().copied();
            c.scale = args.get(1).copied();
        }
        "real" | "double" | "double precision" | "float" => {
            c.ty = "float".into();
            c.bits = Some(64);
        }
        "varchar" | "character varying" | "nvarchar" | "varying character" => {
            c.length = args.first().copied();
        }
        "char" | "character" | "nchar" | "native character" => {
            c.length = Some(args.first().copied().unwrap_or(1));
            c.native = Some(lower.clone());
        }
        "text" | "clob" | "ntext" => {}
        "blob" | "" => c.ty = "binary".into(),
        "date" => c.ty = "date".into(),
        "datetime" | "timestamp" => {
            c.ty = "datetime".into();
            c.timezone = Some(false);
        }
        "time" => {
            c.ty = "time".into();
            c.timezone = Some(false);
        }
        "json" => c.ty = "json".into(),
        "uuid" => c.ty = "uuid".into(),
        _ => {
            // SQLite's own affinity rules, then give up
            c.native = Some(lower.clone());
            if lower.contains("int") {
                c.ty = "integer".into();
                c.bits = Some(64);
            } else if lower.contains("char") || lower.contains("clob") || lower.contains("text") {
                // string already
            } else if lower.contains("blob") {
                c.ty = "binary".into();
            } else if lower.contains("real") || lower.contains("floa") || lower.contains("doub") {
                c.ty = "float".into();
                c.bits = Some(64);
            } else {
                return (c, true);
            }
        }
    }
    (c, false)
}

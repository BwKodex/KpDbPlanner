//! MySQL and MariaDB reader: `information_schema`, one database (the one the
//! URL names), in a read-only transaction on a read-only session.
//!
//! * MySQL has no schemas: a database is the unit, so Objects carry
//!   `schema: None` (a foreign key into another database names it).
//! * Types, defaults, checks and views go through the same hooks as the DDL
//!   reader (`kpdb_core::import::mysql`), so a live import and an import of
//!   the same schema as DDL give the same Project.
//! * `enum(...)` columns become an Enum Object `<table>_<column>`, as in
//!   the DDL reader.
//! * MariaDB differs from MySQL in what the catalog says (see the notes at
//!   [`Flavour`] and in the code): `COLUMN_DEFAULT` is SQL text, a default
//!   foreign key action is reported as `RESTRICT`, `JSON` is `longtext` plus
//!   a `json_valid` check, sequences are tables, and system-versioned
//!   tables have their own `TABLE_TYPE`. A MariaDB `json` column therefore
//!   reads as a string with its check: the catalog cannot tell it from a
//!   `longtext` column declared with that check, which is what the DDL
//!   fixture (`import-mariadb-gaps`) does and expects. Names the server
//!   gives unnamed checks (`<table>_chk_<n>`, `CONSTRAINT_<n>`, the
//!   column's name) are not kept.
//! * Not imported, and listed (KP1253): FULLTEXT and SPATIAL indexes,
//!   prefix and expression indexes, partitioning, generated-column
//!   expressions, system versioning. Triggers, routines and events are not
//!   read at all.
//!
//! Needs MySQL 8.0 or newer, or MariaDB 10.4 or newer (tested with MySQL
//! 8.4 and MariaDB 11.4).

use std::collections::{BTreeMap, HashMap, HashSet};

use kpdb_core::import::model::*;
use kpdb_core::import::mysql as hooks;
use kpdb_core::import::{codes as import_codes, ReadResult};
use kpdb_core::Severity;
use mysql::prelude::Queryable;
use mysql::{AccessMode, Conn, Opts, OptsBuilder, Row, TxOpts};

use crate::readonly::{check, Dialect};
use crate::{codes, diag, CatalogReader, Control, Filter, IntrospectError, Progress, ReadOptions};

pub const DIALECT: &str = "mysql";
pub const MARIADB: &str = "mariadb";

/// Which server family answered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Flavour {
    Mysql,
    Mariadb,
}

pub struct MysqlReader {
    conn: Conn,
    flavour: Flavour,
}

fn q(e: mysql::Error) -> IntrospectError {
    IntrospectError::Query(e.to_string())
}

impl MysqlReader {
    /// Connect with a `mysql://user:pass@host:port/database` URL (MariaDB
    /// too). The session is read-only from the first statement on. TLS:
    /// `?require_ssl=true` (and `verify_ca`, `verify_identity`) as the
    /// `mysql` crate reads them.
    pub fn connect(url: &str) -> Result<Self, IntrospectError> {
        let opts = Opts::from_url(url)
            .map_err(|e| IntrospectError::BadConnection(format!("not a MySQL URL: {e}")))?;
        let opts = OptsBuilder::from_opts(opts)
            .init(vec!["SET SESSION TRANSACTION READ ONLY".to_string()]);
        let mut conn = Conn::new(opts).map_err(|e| IntrospectError::Connect(e.to_string()))?;
        check(Dialect::Mysql, "SELECT VERSION()")?;
        let version: String = conn
            .query_first("SELECT VERSION()")
            .map_err(q)?
            .unwrap_or_default();
        let flavour = if version.to_lowercase().contains("mariadb") {
            Flavour::Mariadb
        } else {
            Flavour::Mysql
        };
        let (major, minor) = version_numbers(&version);
        let ok = match flavour {
            Flavour::Mysql => major >= 8,
            Flavour::Mariadb => (major, minor) >= (10, 4),
        };
        if !ok {
            return Err(IntrospectError::Query(format!(
                "MySQL 8.0 or newer, or MariaDB 10.4 or newer, is required (server is {version})"
            )));
        }
        Ok(MysqlReader { conn, flavour })
    }

    pub fn flavour(&self) -> Flavour {
        self.flavour
    }

    /// Test hook: run a statement straight on the connection, past the
    /// guard, to prove the server refuses writes.
    #[doc(hidden)]
    pub fn try_write_for_test(&mut self, sql: &str) -> Result<(), IntrospectError> {
        self.conn.query_drop(sql).map_err(q)
    }
}

/// `8.4.3` -> (8, 4); MariaDB's `5.5.5-10.6.12-MariaDB` -> (10, 6).
fn version_numbers(v: &str) -> (u32, u32) {
    let v = v.strip_prefix("5.5.5-").unwrap_or(v);
    let mut it = v
        .split(|c: char| !c.is_ascii_digit())
        .filter(|p| !p.is_empty())
        .map(|p| p.parse::<u32>().unwrap_or(0));
    (it.next().unwrap_or(0), it.next().unwrap_or(0))
}

fn s(r: &Row, i: usize) -> Option<String> {
    r.get_opt::<Option<String>, _>(i)
        .and_then(Result::ok)
        .flatten()
}

fn n(r: &Row, i: usize) -> Option<i64> {
    r.get_opt::<Option<i64>, _>(i)
        .and_then(Result::ok)
        .flatten()
}

/// Run a read-only statement.
fn rows(
    tx: &mut mysql::Transaction<'_>,
    sql: &str,
    params: Vec<mysql::Value>,
) -> Result<Vec<Row>, IntrospectError> {
    check(Dialect::Mysql, sql)?;
    tx.exec(sql, params).map_err(q)
}

fn quote_ident(name: &str) -> String {
    format!("`{}`", name.replace('`', "``"))
}

fn marks(n: usize) -> String {
    vec!["?"; n].join(", ")
}

struct Listed {
    name: String,
    kind: String,
    comment: Option<String>,
    collation: Option<String>,
}

impl CatalogReader for MysqlReader {
    fn dialect(&self) -> &'static str {
        match self.flavour {
            Flavour::Mysql => DIALECT,
            Flavour::Mariadb => MARIADB,
        }
    }

    fn read(
        &mut self,
        opts: &ReadOptions,
        ctl: &mut Control<'_>,
    ) -> Result<ReadResult, IntrospectError> {
        let flavour = self.flavour;
        let mut tx = self
            .conn
            .start_transaction(TxOpts::default().set_access_mode(Some(AccessMode::ReadOnly)))
            .map_err(q)?;
        let filter = Filter::new(&opts.include, &opts.exclude);
        let mut diagnostics = Vec::new();

        let db: String = rows(&mut tx, "SELECT DATABASE()", vec![])?
            .first()
            .and_then(|r| s(r, 0))
            .ok_or_else(|| {
                IntrospectError::BadConnection(
                    "the URL names no database: add /<database> to it".into(),
                )
            })?;

        // 1. the listing
        let mut listed: Vec<Listed> = Vec::new();
        for r in rows(
            &mut tx,
            "SELECT TABLE_NAME, TABLE_TYPE, TABLE_COMMENT, TABLE_COLLATION \
             FROM information_schema.TABLES WHERE TABLE_SCHEMA = ? ORDER BY TABLE_NAME",
            vec![db.clone().into()],
        )? {
            let (Some(name), Some(kind)) = (s(&r, 0), s(&r, 1)) else {
                continue;
            };
            if !filter.passes(&QualName::new(None, &name)) {
                continue;
            }
            let comment = s(&r, 2).filter(|c| !c.is_empty() && kind != "VIEW");
            listed.push(Listed {
                name,
                kind,
                comment,
                collation: s(&r, 3),
            });
        }

        // partitioned tables (one query for the database)
        let partitioned: HashSet<String> = rows(
            &mut tx,
            "SELECT DISTINCT TABLE_NAME FROM information_schema.PARTITIONS \
             WHERE TABLE_SCHEMA = ? AND PARTITION_NAME IS NOT NULL",
            vec![db.clone().into()],
        )?
        .iter()
        .filter_map(|r| s(r, 0))
        .collect();

        let total = listed.len();
        ctl.tick(Progress::Listed { total })?;
        ctl.tick(Progress::Reading { done: 0, total })?;

        let mut enums: Vec<SourceObject> = Vec::new();
        let mut sequences: Vec<SourceObject> = Vec::new();
        let mut tables: Vec<SourceObject> = Vec::new();
        let mut views: Vec<SourceObject> = Vec::new();
        let mut done = 0;
        for batch in listed.chunks(opts.batch_size.max(1)) {
            let table_batch: Vec<&Listed> = batch
                .iter()
                .filter(|l| l.kind == "BASE TABLE" || l.kind == "SYSTEM VERSIONED")
                .collect();
            let (mut t, mut e) = read_tables(
                &mut tx,
                flavour,
                &db,
                &table_batch,
                &partitioned,
                &mut diagnostics,
            )?;
            tables.append(&mut t);
            enums.append(&mut e);
            let view_batch: Vec<&Listed> = batch.iter().filter(|l| l.kind == "VIEW").collect();
            if !view_batch.is_empty() {
                views.append(&mut read_views(
                    &mut tx,
                    &db,
                    &view_batch,
                    &mut diagnostics,
                )?);
            }
            for l in batch.iter().filter(|l| l.kind == "SEQUENCE") {
                sequences.push(read_sequence(&mut tx, &db, l)?);
            }
            done += batch.len();
            ctl.tick(Progress::Reading { done, total })?;
        }
        tx.rollback().map_err(q)?;

        let mut objects = enums;
        objects.extend(sequences);
        objects.extend(tables);
        objects.extend(views);
        Ok(ReadResult {
            model: SourceModel { objects },
            diagnostics,
        })
    }
}

fn read_sequence(
    tx: &mut mysql::Transaction<'_>,
    db: &str,
    l: &Listed,
) -> Result<SourceObject, IntrospectError> {
    let r = rows(
        tx,
        &format!(
            "SELECT start_value, increment, minimum_value, maximum_value, cycle_option \
             FROM {}.{}",
            quote_ident(db),
            quote_ident(&l.name)
        ),
        vec![],
    )?;
    let r = r
        .first()
        .ok_or_else(|| IntrospectError::Query(format!("sequence `{}` has no row", l.name)))?;
    let (start, inc, min, max, cycle) = (n(r, 0), n(r, 1), n(r, 2), n(r, 3), n(r, 4));
    // MariaDB always reports bounds; the DDL reader only knows the ones
    // that were written, so leave the defaults unset
    let up = inc.unwrap_or(1) > 0;
    let (default_min, default_max) = if up {
        (1, i64::MAX - 1)
    } else {
        (i64::MIN + 1, -1)
    };
    Ok(SourceObject {
        name: QualName::new(None, &l.name),
        comment: l.comment.clone(),
        body: ObjectBody::Sequence {
            start,
            increment: inc,
            min_value: min.filter(|m| *m != default_min),
            max_value: max.filter(|m| *m != default_max),
            cycle: (cycle == Some(1)).then_some(true),
        },
    })
}

fn read_views(
    tx: &mut mysql::Transaction<'_>,
    db: &str,
    batch: &[&Listed],
    diagnostics: &mut Vec<kpdb_core::Diagnostic>,
) -> Result<Vec<SourceObject>, IntrospectError> {
    let mut defs: HashMap<String, Option<String>> = HashMap::new();
    let mut params: Vec<mysql::Value> = vec![db.into()];
    params.extend(batch.iter().map(|l| mysql::Value::from(l.name.clone())));
    for r in rows(
        tx,
        &format!(
            "SELECT TABLE_NAME, VIEW_DEFINITION FROM information_schema.VIEWS \
             WHERE TABLE_SCHEMA = ? AND TABLE_NAME IN ({})",
            marks(batch.len())
        ),
        params,
    )? {
        if let Some(name) = s(&r, 0) {
            defs.insert(name, s(&r, 1).filter(|d| !d.trim().is_empty()));
        }
    }
    let mut out = Vec::new();
    for l in batch {
        let name = QualName::new(None, &l.name);
        let body = match defs.get(&l.name).cloned().flatten() {
            Some(text) => match hooks::view_from_text(&text) {
                Some(mut v) => {
                    // the catalog qualifies names with the database
                    let prefix = format!("{}.", quote_ident(db));
                    v.definition = v.definition.map(|d| d.replace(&prefix, ""));
                    for d in &mut v.depends_on {
                        if d.schema.as_deref() == Some(db) {
                            d.schema = None;
                        }
                    }
                    v
                }
                None => {
                    diagnostics.push(diag(
                        Severity::Warning,
                        codes::NOT_IMPORTED,
                        format!(
                            "the definition of view `{}` could not be parsed; its dependencies are not imported",
                            l.name
                        ),
                        Some(name.display()),
                    ));
                    SourceView {
                        definition: Some(text),
                        depends_on: Vec::new(),
                    }
                }
            },
            None => {
                diagnostics.push(diag(
                    Severity::Warning,
                    codes::NOT_IMPORTED,
                    format!(
                        "view `{}` has no readable definition (no SHOW VIEW privilege?)",
                        l.name
                    ),
                    Some(name.display()),
                ));
                SourceView::default()
            }
        };
        out.push(SourceObject {
            name,
            comment: None,
            body: ObjectBody::View(body),
        });
    }
    Ok(out)
}

fn read_tables(
    tx: &mut mysql::Transaction<'_>,
    flavour: Flavour,
    db: &str,
    batch: &[&Listed],
    partitioned: &HashSet<String>,
    diagnostics: &mut Vec<kpdb_core::Diagnostic>,
) -> Result<(Vec<SourceObject>, Vec<SourceObject>), IntrospectError> {
    if batch.is_empty() {
        return Ok((Vec::new(), Vec::new()));
    }
    let params = || -> Vec<mysql::Value> {
        let mut p: Vec<mysql::Value> = vec![db.into()];
        p.extend(batch.iter().map(|l| mysql::Value::from(l.name.clone())));
        p
    };
    let in_list = marks(batch.len());
    let mut tables: BTreeMap<&str, SourceTable> = batch
        .iter()
        .map(|l| (l.name.as_str(), SourceTable::default()))
        .collect();
    let by_name: HashMap<&str, &Listed> = batch.iter().map(|l| (l.name.as_str(), *l)).collect();
    let mut enums: Vec<SourceObject> = Vec::new();

    for l in batch {
        if l.kind == "SYSTEM VERSIONED" {
            diagnostics.push(diag(
                Severity::Warning,
                codes::NOT_IMPORTED,
                format!(
                    "system versioning of table `{}` is not imported (the model cannot express it)",
                    l.name
                ),
                Some(l.name.clone()),
            ));
        }
        if partitioned.contains(&l.name) {
            diagnostics.push(diag(
                Severity::Warning,
                codes::NOT_IMPORTED,
                format!(
                    "partitioning of table `{}` is not imported (the model cannot express it)",
                    l.name
                ),
                Some(l.name.clone()),
            ));
        }
    }

    // columns
    for r in rows(
        tx,
        &format!(
            "SELECT TABLE_NAME, COLUMN_NAME, COLUMN_TYPE, IS_NULLABLE, COLUMN_DEFAULT, EXTRA, \
                    COLUMN_COMMENT, COLLATION_NAME, GENERATION_EXPRESSION \
             FROM information_schema.COLUMNS \
             WHERE TABLE_SCHEMA = ? AND TABLE_NAME IN ({in_list}) \
             ORDER BY TABLE_NAME, ORDINAL_POSITION"
        ),
        params(),
    )? {
        let (Some(table), Some(name), Some(type_text)) = (s(&r, 0), s(&r, 1), s(&r, 2)) else {
            continue;
        };
        let c = ColRow {
            nullable: s(&r, 3).as_deref() == Some("YES"),
            default: s(&r, 4),
            extra: s(&r, 5).unwrap_or_default(),
            comment: s(&r, 6).filter(|c| !c.is_empty()),
            collation: s(&r, 7),
            generated: s(&r, 8).filter(|g| !g.is_empty()),
            name,
            type_text,
        };
        let Some(l) = by_name.get(table.as_str()) else {
            continue;
        };
        // MySQL 8.0.30+ may add an invisible generated primary key
        if c.name == "my_row_id" && c.extra.to_lowercase().contains("invisible") {
            continue;
        }
        let (col, extra_enum, notes) = column(&c, l, flavour, db);
        diagnostics.extend(notes);
        enums.extend(extra_enum);
        tables
            .get_mut(table.as_str())
            .expect("listed")
            .columns
            .insert(c.name, col);
    }

    // indexes, primary and unique keys
    struct Ix {
        unique: bool,
        columns: Vec<Option<String>>,
        prefix: bool,
        kind: String,
    }
    let mut index_rows: BTreeMap<(String, String), Ix> = BTreeMap::new();
    for r in rows(
        tx,
        &format!(
            "SELECT TABLE_NAME, INDEX_NAME, NON_UNIQUE, SEQ_IN_INDEX, COLUMN_NAME, SUB_PART, INDEX_TYPE \
             FROM information_schema.STATISTICS \
             WHERE TABLE_SCHEMA = ? AND TABLE_NAME IN ({in_list}) \
             ORDER BY TABLE_NAME, INDEX_NAME, SEQ_IN_INDEX"
        ),
        params(),
    )? {
        let (Some(table), Some(index)) = (s(&r, 0), s(&r, 1)) else {
            continue;
        };
        let ix = index_rows.entry((table, index)).or_insert_with(|| Ix {
            unique: n(&r, 2) == Some(0),
            columns: Vec::new(),
            prefix: false,
            kind: s(&r, 6).unwrap_or_default(),
        });
        ix.columns.push(s(&r, 4));
        ix.prefix |= n(&r, 5).is_some();
    }

    // foreign keys
    struct Fk {
        columns: Vec<String>,
        schema: String,
        table: String,
        ref_columns: Vec<String>,
        update: String,
        delete: String,
    }
    let mut fks: BTreeMap<(String, String), Fk> = BTreeMap::new();
    for r in rows(
        tx,
        &format!(
            "SELECT k.TABLE_NAME, k.CONSTRAINT_NAME, k.COLUMN_NAME, k.REFERENCED_TABLE_SCHEMA, \
                    k.REFERENCED_TABLE_NAME, k.REFERENCED_COLUMN_NAME, r.UPDATE_RULE, r.DELETE_RULE \
             FROM information_schema.KEY_COLUMN_USAGE k \
             JOIN information_schema.REFERENTIAL_CONSTRAINTS r \
               ON r.CONSTRAINT_SCHEMA = k.CONSTRAINT_SCHEMA \
              AND r.CONSTRAINT_NAME = k.CONSTRAINT_NAME AND r.TABLE_NAME = k.TABLE_NAME \
             WHERE k.TABLE_SCHEMA = ? AND k.TABLE_NAME IN ({in_list}) \
               AND k.REFERENCED_TABLE_NAME IS NOT NULL \
             ORDER BY k.TABLE_NAME, k.CONSTRAINT_NAME, k.ORDINAL_POSITION"
        ),
        params(),
    )? {
        let (Some(table), Some(name), Some(col)) = (s(&r, 0), s(&r, 1), s(&r, 2)) else {
            continue;
        };
        let fk = fks.entry((table, name)).or_insert_with(|| Fk {
            columns: Vec::new(),
            schema: s(&r, 3).unwrap_or_default(),
            table: s(&r, 4).unwrap_or_default(),
            ref_columns: Vec::new(),
            update: s(&r, 6).unwrap_or_default(),
            delete: s(&r, 7).unwrap_or_default(),
        });
        fk.columns.push(col);
        fk.ref_columns.extend(s(&r, 5));
    }
    for ((table, name), fk) in &fks {
        tables
            .get_mut(table.as_str())
            .expect("listed")
            .foreign_keys
            .push(SourceForeignKey {
                name: Some(name.clone()),
                columns: fk.columns.clone(),
                references: QualName::new(
                    (fk.schema != db).then_some(fk.schema.as_str()),
                    &fk.table,
                ),
                references_columns: fk.ref_columns.clone(),
                on_delete: action(&fk.delete, flavour),
                on_update: action(&fk.update, flavour),
            });
    }

    for ((table, index), ix) in index_rows {
        let t = tables.get_mut(table.as_str()).expect("listed");
        let label = format!("`{index}` of `{table}`");
        if index == "PRIMARY" {
            t.primary_key = ix.columns.into_iter().flatten().collect();
            continue;
        }
        if ix.kind == "FULLTEXT" || ix.kind == "SPATIAL" {
            diagnostics.push(diag(
                Severity::Warning,
                codes::NOT_IMPORTED,
                format!(
                    "{} index {label} is not imported (the model cannot express it)",
                    ix.kind
                ),
                Some(table.clone()),
            ));
            continue;
        }
        let columns: Option<Vec<String>> = ix.columns.into_iter().collect();
        let Some(columns) = columns.filter(|_| !ix.prefix) else {
            diagnostics.push(diag(
                Severity::Warning,
                codes::NOT_IMPORTED,
                format!("expression or prefix index {label} is not imported (the model cannot express it)"),
                Some(table.clone()),
            ));
            continue;
        };
        // InnoDB creates an index for a foreign key when none exists, named
        // like the key; the catalog cannot tell it from one written by hand
        if fks
            .get(&(table.clone(), index.clone()))
            .is_some_and(|fk| fk.columns == columns)
        {
            continue;
        }
        if ix.kind == "HASH" {
            diagnostics.push(diag(
                Severity::Warning,
                codes::NOT_IMPORTED,
                format!("the HASH index type of index {label} is not imported"),
                Some(table.clone()),
            ));
        }
        if ix.unique {
            t.unique.push(SourceUnique {
                name: Some(index),
                columns,
            });
        } else {
            t.indexes.push(SourceIndex {
                name: Some(index),
                columns,
                unique: false,
            });
        }
    }

    // check constraints
    let mut params_c: Vec<mysql::Value> = vec![db.into()];
    params_c.extend(batch.iter().map(|l| mysql::Value::from(l.name.clone())));
    for r in rows(
        tx,
        &format!(
            "SELECT tc.TABLE_NAME, tc.CONSTRAINT_NAME, cc.CHECK_CLAUSE \
             FROM information_schema.TABLE_CONSTRAINTS tc \
             JOIN information_schema.CHECK_CONSTRAINTS cc \
               ON cc.CONSTRAINT_SCHEMA = tc.CONSTRAINT_SCHEMA AND cc.CONSTRAINT_NAME = tc.CONSTRAINT_NAME \
             WHERE tc.CONSTRAINT_TYPE = 'CHECK' AND tc.TABLE_SCHEMA = ? AND tc.TABLE_NAME IN ({in_list}) \
             ORDER BY tc.TABLE_NAME, tc.CONSTRAINT_NAME"
        ),
        params_c,
    )? {
        let (Some(table), Some(name), Some(clause)) = (s(&r, 0), s(&r, 1), s(&r, 2)) else {
            continue;
        };
        let t = tables.get_mut(table.as_str()).expect("listed");
        t.checks.push(SourceCheck {
            name: if generated_check_name(&table, &name, flavour, t.columns.contains_key(&name)) {
                None
            } else {
                Some(name)
            },
            expression: hooks::check_expression(&clause),
        });
    }

    let out = batch
        .iter()
        .map(|l| SourceObject {
            name: QualName::new(None, &l.name),
            comment: l.comment.clone(),
            body: ObjectBody::Table(tables.remove(l.name.as_str()).expect("listed")),
        })
        .collect();
    Ok((out, enums))
}

/// The name the server gave a check the DDL left unnamed: MySQL
/// `<table>_chk_<n>`; MariaDB `CONSTRAINT_<n>` for a table-level check and
/// the column's own name for a column-level one.
fn generated_check_name(table: &str, name: &str, flavour: Flavour, is_column: bool) -> bool {
    let digits = |n: &str| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit());
    match flavour {
        Flavour::Mysql => name
            .strip_prefix(table)
            .and_then(|r| r.strip_prefix("_chk_"))
            .is_some_and(digits),
        Flavour::Mariadb => name.strip_prefix("CONSTRAINT_").is_some_and(digits) || is_column,
    }
}

struct ColRow {
    name: String,
    type_text: String,
    nullable: bool,
    default: Option<String>,
    extra: String,
    comment: Option<String>,
    collation: Option<String>,
    generated: Option<String>,
}

/// One column, the Enum Object it brings along, and what to report.
fn column(
    c: &ColRow,
    table: &Listed,
    flavour: Flavour,
    db: &str,
) -> (
    SourceColumn,
    Option<SourceObject>,
    Vec<kpdb_core::Diagnostic>,
) {
    let id_path = format!("{}.{}", table.name, c.name);
    let mut notes = Vec::new();
    let mut col = SourceColumn::new("string");
    let mut enum_object = None;
    let mapped = hooks::apply_native_type(&c.type_text, &mut col);
    if let Some(values) = enum_values(&c.type_text) {
        let ename = QualName::new(None, &format!("{}_{}", table.name, c.name));
        enum_object = Some(SourceObject {
            name: ename.clone(),
            comment: None,
            body: ObjectBody::Enum { values },
        });
        col.ty = "enum".into();
        col.native = None;
        col.user_type = Some(ename);
    } else if mapped.unknown {
        notes.push(diag(
            Severity::Warning,
            import_codes::UNKNOWN_TYPE,
            format!(
                "type `{}` is not modelled; imported as a string with the native type",
                c.type_text
            ),
            Some(id_path.clone()),
        ));
    }
    col.nullable = c.nullable;
    col.comment = c.comment.clone();

    // what the DDL reader keeps in the native option besides the type
    let mut extra = String::new();
    if let (Some(coll), Some(table_coll)) = (&c.collation, &table.collation) {
        if coll != table_coll {
            extra.push_str(&format!(" COLLATE {coll}"));
        }
    }
    if let Some(on_update) = on_update(&c.extra) {
        extra.push_str(&format!(" ON UPDATE {on_update}"));
    }
    if let Some(expr) = &c.generated {
        let mode = if c.extra.to_uppercase().contains("STORED") {
            "STORED"
        } else {
            "VIRTUAL"
        };
        // the server prints the expression already parenthesised
        let expr = if wrapped(expr) {
            expr.clone()
        } else {
            format!("({expr})")
        };
        extra.push_str(&format!(" GENERATED ALWAYS AS {expr} {mode}"));
        notes.push(diag(
            Severity::Warning,
            codes::NOT_IMPORTED,
            "a generated column's expression is not imported (the model cannot express it)".into(),
            Some(id_path),
        ));
    } else if let Some(text) = default_text(c, flavour) {
        col.default = Some(
            sequence_default(&text, db).unwrap_or_else(|| hooks::default_from_text(&text, &col.ty)),
        );
    }
    if !extra.is_empty() {
        let base = col
            .native
            .clone()
            .unwrap_or_else(|| c.type_text.to_lowercase());
        col.native = Some(format!("{base}{extra}"));
    }
    if c.extra.to_lowercase().contains("auto_increment") {
        col.identity = true;
        col.nullable = false;
    }
    (col, enum_object, notes)
}

/// MariaDB's `nextval(`db`.`seq`)` default: a draw from a sequence.
fn sequence_default(text: &str, db: &str) -> Option<SourceDefault> {
    let lower = text.to_lowercase();
    if !lower.starts_with("nextval(") || !text.ends_with(')') {
        return None;
    }
    let inner = &text["nextval(".len()..text.len() - 1];
    let parts: Vec<&str> = inner
        .split('.')
        .map(|p| p.trim().trim_matches('`'))
        .collect();
    let name = match parts.as_slice() {
        [n] => QualName::new(None, n),
        [d, n] => QualName::new((*d != db).then_some(*d), n),
        _ => return None,
    };
    Some(SourceDefault::Sequence { name })
}

/// Whether one pair of parentheses encloses all of `e`.
fn wrapped(e: &str) -> bool {
    if !(e.starts_with('(') && e.ends_with(')')) {
        return false;
    }
    let mut depth = 0;
    for (i, ch) in e.char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 && i != e.len() - 1 {
                    return false;
                }
            }
            _ => {}
        }
    }
    true
}

/// The default as SQL text, or none.
fn default_text(c: &ColRow, flavour: Flavour) -> Option<String> {
    let d = c.default.as_ref()?;
    if d.eq_ignore_ascii_case("NULL") {
        // MariaDB prints a declared `DEFAULT NULL` as the text NULL
        return None;
    }
    // MySQL prints literals bare and expressions flagged DEFAULT_GENERATED;
    // MariaDB prints SQL (strings quoted)
    let generated = c.extra.to_uppercase().contains("DEFAULT_GENERATED");
    if generated || flavour == Flavour::Mariadb {
        Some(d.clone())
    } else {
        Some(format!("'{}'", d.replace('\\', "\\\\").replace('\'', "''")))
    }
}

/// `on update CURRENT_TIMESTAMP(3)` in `EXTRA`.
fn on_update(extra: &str) -> Option<String> {
    let lower = extra.to_lowercase();
    let at = lower.find("on update ")?;
    let v = extra[at + "on update ".len()..].trim();
    // MariaDB prints `current_timestamp()`
    let v = v.to_uppercase();
    Some(v.replace("CURRENT_TIMESTAMP()", "CURRENT_TIMESTAMP"))
}

/// The values of `enum('a','b')`, `''` meaning a quote.
fn enum_values(ty: &str) -> Option<Vec<String>> {
    let inner = ty
        .strip_prefix("enum(")
        .or_else(|| ty.strip_prefix("ENUM("))?
        .strip_suffix(')')?;
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut chars = inner.chars().peekable();
    let mut in_str = false;
    while let Some(ch) = chars.next() {
        match (in_str, ch) {
            (false, '\'') => in_str = true,
            (true, '\'') if chars.peek() == Some(&'\'') => {
                cur.push('\'');
                chars.next();
            }
            (true, '\\') => {
                if let Some(x) = chars.next() {
                    cur.push(x);
                }
            }
            (true, '\'') => {
                in_str = false;
                out.push(std::mem::take(&mut cur));
            }
            (true, x) => cur.push(x),
            (false, _) => {}
        }
    }
    Some(out)
}

fn action(rule: &str, flavour: Flavour) -> Option<String> {
    match rule {
        "CASCADE" => Some("cascade".into()),
        "SET NULL" => Some("set_null".into()),
        "SET DEFAULT" => Some("set_default".into()),
        // MySQL: no clause is NO ACTION, an explicit RESTRICT is kept.
        // MariaDB: no clause is reported as RESTRICT, so it cannot be told
        // from an explicit one; both are the default.
        "RESTRICT" if flavour == Flavour::Mysql => Some("restrict".into()),
        _ => None,
    }
}

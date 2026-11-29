//! PostgreSQL reader: `pg_catalog`, in one read-only, repeatable-read
//! transaction (so a batch never sees a half-applied change), a few queries
//! per batch of relations selected by oid.
//!
//! * comments: `pg_description` (`obj_description`, `col_description`);
//! * view dependencies: `pg_rewrite` / `pg_depend`, not a parse of the text;
//! * `serial` and identity columns: an owned sequence becomes `identity`
//!   and is not listed as an object (as the DDL reader does for `serial`);
//! * extension-owned objects, system schemas, partitions, materialized
//!   views and foreign tables are not imported (the last three are listed
//!   in the report).
//!
//! Needs PostgreSQL 12 or newer.

use std::collections::HashMap;

use kpdb_core::import::model::*;
use kpdb_core::import::postgres::{apply_native_type, default_from_text};
use kpdb_core::import::{codes as import_codes, ReadResult};
use kpdb_core::Severity;
use postgres::types::ToSql;
use postgres::{Client, IsolationLevel, Row, Transaction};

use crate::readonly::{check, Dialect};
use crate::{codes, diag, CatalogReader, Control, Filter, IntrospectError, Progress, ReadOptions};

pub const DIALECT: &str = "postgresql";

pub struct PostgresReader {
    client: Client,
}

fn q(e: postgres::Error) -> IntrospectError {
    // the server's message, not just "db error"
    match e.as_db_error() {
        Some(d) => IntrospectError::Query(format!("{} ({})", d.message(), d.code().code())),
        None => IntrospectError::Query(e.to_string()),
    }
}

impl PostgresReader {
    /// Connect with a `postgres://` URL (or key=value string). The session
    /// is read-only from the first statement on. TLS is used when the
    /// server offers it (unless `sslmode=disable`).
    pub fn connect(url: &str) -> Result<Self, IntrospectError> {
        let mut cfg: postgres::Config = url
            .parse()
            .map_err(|e| IntrospectError::BadConnection(format!("not a PostgreSQL URL: {e}")))?;
        cfg.options("-c default_transaction_read_only=on");
        cfg.application_name("kpdb");
        let client = if cfg.get_ssl_mode() == postgres::config::SslMode::Disable {
            cfg.connect(postgres::NoTls)
        } else {
            let tls = native_tls::TlsConnector::new()
                .map_err(|e| IntrospectError::Connect(e.to_string()))?;
            cfg.connect(postgres_native_tls::MakeTlsConnector::new(tls))
        }
        .map_err(|e| IntrospectError::Connect(e.to_string()))?;
        Ok(PostgresReader { client })
    }
}

impl PostgresReader {
    /// Whether the server reports the session as read-only.
    pub fn session_is_read_only(&mut self) -> Result<bool, IntrospectError> {
        check(Dialect::Postgres, "SHOW transaction_read_only")?;
        let row = self
            .client
            .query_one("SHOW transaction_read_only", &[])
            .map_err(q)?;
        Ok(row.get::<_, String>(0) == "on")
    }

    /// Test hook: try a write straight on the connection, past the guard,
    /// to prove the server refuses.
    #[doc(hidden)]
    pub fn try_write_for_test(&mut self) -> Result<(), IntrospectError> {
        self.client
            .batch_execute("CREATE TABLE kpdb_probe (x int)")
            .map_err(q)
    }
}

/// Run a read-only statement.
fn rows(
    tx: &mut Transaction<'_>,
    sql: &str,
    params: &[&(dyn ToSql + Sync)],
) -> Result<Vec<Row>, IntrospectError> {
    check(Dialect::Postgres, sql)?;
    tx.query(sql, params).map_err(q)
}

struct Rel {
    oid: i64,
    name: QualName,
    kind: char,
    comment: Option<String>,
}

const SYSTEM_SCHEMAS: &str = "n.nspname NOT IN ('pg_catalog', 'information_schema') \
    AND n.nspname NOT LIKE 'pg\\_toast%' AND n.nspname NOT LIKE 'pg\\_temp\\_%'";

/// Not a member of an extension.
const NOT_EXTENSION: &str =
    "NOT EXISTS (SELECT 1 FROM pg_depend x WHERE x.classid = 'pg_class'::regclass \
    AND x.objid = c.oid AND x.deptype = 'e')";

impl CatalogReader for PostgresReader {
    fn dialect(&self) -> &'static str {
        DIALECT
    }

    fn read(
        &mut self,
        opts: &ReadOptions,
        ctl: &mut Control<'_>,
    ) -> Result<ReadResult, IntrospectError> {
        let mut tx = self
            .client
            .build_transaction()
            .read_only(true)
            .isolation_level(IsolationLevel::RepeatableRead)
            .start()
            .map_err(q)?;
        let filter = Filter::new(&opts.include, &opts.exclude);
        let mut diagnostics = Vec::new();

        let version: i32 = rows(
            &mut tx,
            "SELECT current_setting('server_version_num')::int4",
            &[],
        )?[0]
            .get(0);
        if version < 120_000 {
            return Err(IntrospectError::Query(format!(
                "PostgreSQL 12 or newer is required (server is {version})"
            )));
        }

        // 1. the listing: relations, enums and sequences
        let rels: Vec<Rel> = rows(
            &mut tx,
            &format!(
                "SELECT c.oid::int8, n.nspname::text, c.relname::text, c.relkind::text, \
                        c.relispartition, obj_description(c.oid, 'pg_class') \
                 FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace \
                 WHERE c.relkind IN ('r', 'p', 'v', 'm', 'f') AND {SYSTEM_SCHEMAS} AND {NOT_EXTENSION} \
                 ORDER BY n.nspname, c.relname"
            ),
            &[],
        )?
        .into_iter()
        .filter_map(|r| {
            let name = QualName::new(Some(&r.get::<_, String>(1)), &r.get::<_, String>(2));
            let kind = r.get::<_, String>(3).chars().next().unwrap_or('r');
            if !filter.passes(&name) {
                return None;
            }
            let partition: bool = r.get(4);
            let skipped = match (kind, partition) {
                ('m', _) => Some("materialized view"),
                ('f', _) => Some("foreign table"),
                (_, true) => Some("partition"),
                _ => None,
            };
            if let Some(what) = skipped {
                diagnostics.push(diag(
                    Severity::Warning,
                    codes::NOT_IMPORTED,
                    format!(
                        "{what} `{}` is not imported (the model cannot express it)",
                        name.display()
                    ),
                    Some(name.display()),
                ));
                return None;
            }
            Some(Rel {
                oid: r.get(0),
                name,
                kind,
                comment: r.get(5),
            })
        })
        .collect();

        let enums: Vec<SourceObject> = rows(
            &mut tx,
            &format!(
                "SELECT n.nspname::text, t.typname::text, obj_description(t.oid, 'pg_type'), \
                        array(SELECT e.enumlabel::text FROM pg_enum e WHERE e.enumtypid = t.oid \
                              ORDER BY e.enumsortorder) \
                 FROM pg_type t JOIN pg_namespace n ON n.oid = t.typnamespace \
                 WHERE t.typtype = 'e' AND {SYSTEM_SCHEMAS} \
                   AND NOT EXISTS (SELECT 1 FROM pg_depend x WHERE x.classid = 'pg_type'::regclass \
                                   AND x.objid = t.oid AND x.deptype = 'e') \
                 ORDER BY n.nspname, t.typname"
            ),
            &[],
        )?
        .into_iter()
        .map(|r| SourceObject {
            name: QualName::new(Some(&r.get::<_, String>(0)), &r.get::<_, String>(1)),
            comment: r.get(2),
            body: ObjectBody::Enum { values: r.get(3) },
        })
        .filter(|o| filter.passes(&o.name))
        .collect();

        let sequences: Vec<SourceObject> = rows(
            &mut tx,
            &format!(
                "SELECT n.nspname::text, c.relname::text, obj_description(c.oid, 'pg_class'), \
                        s.seqstart, s.seqincrement, s.seqmin, s.seqmax, s.seqcycle, s.seqtypid::int8 \
                 FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace \
                 JOIN pg_sequence s ON s.seqrelid = c.oid \
                 WHERE c.relkind = 'S' AND {SYSTEM_SCHEMAS} AND {NOT_EXTENSION} \
                   AND NOT EXISTS (SELECT 1 FROM pg_depend d WHERE d.classid = 'pg_class'::regclass \
                                   AND d.objid = c.oid AND d.refclassid = 'pg_class'::regclass \
                                   AND d.deptype IN ('a', 'i')) \
                 ORDER BY n.nspname, c.relname"
            ),
            &[],
        )?
        .into_iter()
        .map(|r| {
            let (start, inc, min, max, cycle, ty): (i64, i64, i64, i64, bool, i64) =
                (r.get(3), r.get(4), r.get(5), r.get(6), r.get(7), r.get(8));
            // PostgreSQL always reports bounds; the DDL reader only knows
            // the ones that were written, so leave the defaults unset
            let type_max = match ty {
                21 => i64::from(i16::MAX),
                23 => i64::from(i32::MAX),
                _ => i64::MAX,
            };
            let (default_min, default_max) = if inc > 0 {
                (1, type_max)
            } else {
                (-type_max, -1)
            };
            SourceObject {
                name: QualName::new(Some(&r.get::<_, String>(0)), &r.get::<_, String>(1)),
                comment: r.get(2),
                body: ObjectBody::Sequence {
                    start: Some(start),
                    increment: Some(inc),
                    min_value: (min != default_min).then_some(min),
                    max_value: (max != default_max).then_some(max),
                    cycle: cycle.then_some(true),
                },
            }
        })
        .filter(|o| filter.passes(&o.name))
        .collect();

        let total = rels.len() + enums.len() + sequences.len();
        ctl.tick(Progress::Listed { total })?;
        let mut done = enums.len() + sequences.len();
        ctl.tick(Progress::Reading { done, total })?;

        // 2. relations, a batch of oids at a time
        let mut tables: Vec<SourceObject> = Vec::new();
        let mut views: Vec<SourceObject> = Vec::new();
        for batch in rels.chunks(opts.batch_size.max(1)) {
            let mut t = read_tables(
                &mut tx,
                batch.iter().filter(|r| r.kind != 'v').collect(),
                &mut diagnostics,
            )?;
            tables.append(&mut t);
            let view_rels: Vec<&Rel> = batch.iter().filter(|r| r.kind == 'v').collect();
            if !view_rels.is_empty() {
                views.append(&mut read_views(&mut tx, view_rels)?);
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

fn read_views(
    tx: &mut Transaction<'_>,
    batch: Vec<&Rel>,
) -> Result<Vec<SourceObject>, IntrospectError> {
    let oids: Vec<i64> = batch.iter().map(|r| r.oid).collect();
    let defs: HashMap<i64, Option<String>> = rows(
        tx,
        "SELECT c.oid::int8, pg_get_viewdef(c.oid, true) FROM pg_class c WHERE c.oid::int8 = ANY($1)",
        &[&oids],
    )?
    .into_iter()
    .map(|r| (r.get(0), r.get(1)))
    .collect();
    let mut deps: HashMap<i64, Vec<QualName>> = HashMap::new();
    for r in rows(
        tx,
        "SELECT DISTINCT v.oid::int8, dn.nspname::text, dc.relname::text \
         FROM pg_class v \
         JOIN pg_rewrite w ON w.ev_class = v.oid \
         JOIN pg_depend d ON d.classid = 'pg_rewrite'::regclass AND d.objid = w.oid \
                         AND d.refclassid = 'pg_class'::regclass \
         JOIN pg_class dc ON dc.oid = d.refobjid \
         JOIN pg_namespace dn ON dn.oid = dc.relnamespace \
         WHERE v.oid::int8 = ANY($1) AND dc.oid <> v.oid \
         ORDER BY 1, 2, 3",
        &[&oids],
    )? {
        deps.entry(r.get(0)).or_default().push(QualName::new(
            Some(&r.get::<_, String>(1)),
            &r.get::<_, String>(2),
        ));
    }
    Ok(batch
        .into_iter()
        .map(|rel| SourceObject {
            name: rel.name.clone(),
            comment: rel.comment.clone(),
            body: ObjectBody::View(SourceView {
                definition: defs
                    .get(&rel.oid)
                    .cloned()
                    .flatten()
                    .map(|d| d.trim().to_string()),
                depends_on: deps.remove(&rel.oid).unwrap_or_default(),
            }),
        })
        .collect())
}

struct ColRow {
    table: i64,
    name: String,
    type_text: String,
    notnull: bool,
    identity: String,
    generated: String,
    default: Option<String>,
    typtype: String,
    type_schema: String,
    type_name: String,
    comment: Option<String>,
    seq: Option<QualName>,
    seq_owned: bool,
}

fn read_tables(
    tx: &mut Transaction<'_>,
    batch: Vec<&Rel>,
    diagnostics: &mut Vec<kpdb_core::Diagnostic>,
) -> Result<Vec<SourceObject>, IntrospectError> {
    if batch.is_empty() {
        return Ok(Vec::new());
    }
    let oids: Vec<i64> = batch.iter().map(|r| r.oid).collect();
    let mut tables: HashMap<i64, SourceTable> =
        oids.iter().map(|o| (*o, SourceTable::default())).collect();
    let names: HashMap<i64, &QualName> = batch.iter().map(|r| (r.oid, &r.name)).collect();

    // columns, with defaults and the sequence a default draws from
    let cols = rows(
        tx,
        "SELECT a.attrelid::int8, a.attname::text, format_type(a.atttypid, a.atttypmod), \
                a.attnotnull, a.attidentity::text, a.attgenerated::text, \
                pg_get_expr(ad.adbin, ad.adrelid), t.typtype::text, tn.nspname::text, \
                t.typname::text, col_description(a.attrelid, a.attnum), \
                seq.nspname::text, seq.relname::text, \
                COALESCE(EXISTS (SELECT 1 FROM pg_depend o WHERE o.classid = 'pg_class'::regclass \
                                 AND o.objid = seq.oid AND o.refobjid = a.attrelid \
                                 AND o.refobjsubid = a.attnum AND o.deptype IN ('a', 'i')), false) \
         FROM pg_attribute a \
         JOIN pg_type t ON t.oid = a.atttypid \
         JOIN pg_namespace tn ON tn.oid = t.typnamespace \
         LEFT JOIN pg_attrdef ad ON ad.adrelid = a.attrelid AND ad.adnum = a.attnum \
         LEFT JOIN LATERAL (SELECT c.oid, c.relname, n.nspname \
                            FROM pg_depend d \
                            JOIN pg_class c ON c.oid = d.refobjid AND c.relkind = 'S' \
                            JOIN pg_namespace n ON n.oid = c.relnamespace \
                            WHERE d.classid = 'pg_attrdef'::regclass AND d.objid = ad.oid \
                              AND d.refclassid = 'pg_class'::regclass LIMIT 1) seq ON true \
         WHERE a.attrelid::int8 = ANY($1) AND a.attnum > 0 AND NOT a.attisdropped \
         ORDER BY a.attrelid, a.attnum",
        &[&oids],
    )?;
    for r in cols {
        let c = ColRow {
            table: r.get(0),
            name: r.get(1),
            type_text: r.get(2),
            notnull: r.get(3),
            identity: r.get(4),
            generated: r.get(5),
            default: r.get(6),
            typtype: r.get(7),
            type_schema: r.get(8),
            type_name: r.get(9),
            comment: r.get(10),
            seq: r
                .get::<_, Option<String>>(11)
                .zip(r.get::<_, Option<String>>(12))
                .map(|(s, n)| QualName::new(Some(&s), &n)),
            seq_owned: r.get(13),
        };
        let table = names[&c.table];
        let (col, notes) = column(&c, table);
        diagnostics.extend(notes);
        tables
            .get_mut(&c.table)
            .expect("listed")
            .columns
            .insert(c.name, col);
    }

    // constraints: primary key, unique, foreign keys, checks
    for r in rows(
        tx,
        "SELECT con.conrelid::int8, con.conname::text, con.contype::text, \
                array(SELECT a.attname::text FROM unnest(con.conkey) WITH ORDINALITY k(attnum, ord) \
                      JOIN pg_attribute a ON a.attrelid = con.conrelid AND a.attnum = k.attnum \
                      ORDER BY k.ord), \
                pg_get_constraintdef(con.oid), fn.nspname::text, fc.relname::text, \
                array(SELECT a.attname::text FROM unnest(con.confkey) WITH ORDINALITY k(attnum, ord) \
                      JOIN pg_attribute a ON a.attrelid = con.confrelid AND a.attnum = k.attnum \
                      ORDER BY k.ord), \
                con.confdeltype::text, con.confupdtype::text \
         FROM pg_constraint con \
         LEFT JOIN pg_class fc ON fc.oid = con.confrelid \
         LEFT JOIN pg_namespace fn ON fn.oid = fc.relnamespace \
         WHERE con.conrelid::int8 = ANY($1) AND con.contype IN ('p', 'u', 'f', 'c', 'x') \
         ORDER BY con.conrelid, con.oid",
        &[&oids],
    )? {
        let oid: i64 = r.get(0);
        let name: String = r.get(1);
        let kind: String = r.get(2);
        let columns: Vec<String> = r.get(3);
        let def: String = r.get(4);
        let t = tables.get_mut(&oid).expect("listed");
        match kind.as_str() {
            "p" => t.primary_key = columns,
            "u" => t.unique.push(SourceUnique {
                name: Some(name),
                columns,
            }),
            "c" => t.checks.push(SourceCheck {
                name: Some(name),
                expression: check_expression(&def),
            }),
            "f" => t.foreign_keys.push(SourceForeignKey {
                name: Some(name),
                columns,
                references: QualName::new(
                    Some(&r.get::<_, String>(5)),
                    &r.get::<_, String>(6),
                ),
                references_columns: r.get(7),
                on_delete: action(&r.get::<_, String>(8)),
                on_update: action(&r.get::<_, String>(9)),
            }),
            _ => diagnostics.push(diag(
                Severity::Warning,
                codes::NOT_IMPORTED,
                format!("exclusion constraint `{name}` is not imported (the model cannot express it)"),
                Some(names[&oid].display()),
            )),
        }
    }

    // indexes that are not behind a constraint
    for r in rows(
        tx,
        "SELECT i.indrelid::int8, ic.relname::text, i.indisunique, \
                i.indpred IS NOT NULL, \
                array(SELECT a.attname::text FROM unnest(i.indkey::int2[]) WITH ORDINALITY k(attnum, ord) \
                      LEFT JOIN pg_attribute a ON a.attrelid = i.indrelid AND a.attnum = k.attnum \
                      WHERE k.ord <= i.indnkeyatts ORDER BY k.ord), \
                i.indexprs IS NOT NULL \
         FROM pg_index i JOIN pg_class ic ON ic.oid = i.indexrelid \
         WHERE i.indrelid::int8 = ANY($1) \
           AND NOT EXISTS (SELECT 1 FROM pg_constraint c WHERE c.conindid = i.indexrelid \
                           AND c.contype IN ('p', 'u', 'x')) \
         ORDER BY i.indrelid, ic.relname",
        &[&oids],
    )? {
        let oid: i64 = r.get(0);
        let name: String = r.get(1);
        let partial: bool = r.get(3);
        let columns: Vec<Option<String>> = r.get(4);
        let expr: bool = r.get(5);
        let columns: Option<Vec<String>> = columns.into_iter().collect();
        match (columns, partial || expr) {
            (Some(columns), false) => tables.get_mut(&oid).expect("listed").indexes.push(SourceIndex {
                name: Some(name),
                columns,
                unique: r.get(2),
            }),
            _ => diagnostics.push(diag(
                Severity::Warning,
                codes::NOT_IMPORTED,
                format!("an expression or partial index `{name}` is not imported (the model cannot express it)"),
                Some(names[&oid].display()),
            )),
        }
    }

    Ok(batch
        .into_iter()
        .map(|rel| SourceObject {
            name: rel.name.clone(),
            comment: rel.comment.clone(),
            body: ObjectBody::Table(tables.remove(&rel.oid).expect("listed")),
        })
        .collect())
}

/// One column, and what to report about it.
fn column(c: &ColRow, table: &QualName) -> (SourceColumn, Vec<kpdb_core::Diagnostic>) {
    let id_path = format!("{}.{}", table.display(), c.name);
    let schema = table.schema.as_deref().unwrap_or("public");
    let mut notes = Vec::new();
    let mut col = SourceColumn::new("string");
    if c.typtype == "e" {
        col.ty = "enum".into();
        col.user_type = Some(QualName::new(Some(&c.type_schema), &c.type_name));
    } else if apply_native_type(&c.type_text, &mut col).unknown {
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
    col.nullable = !c.notnull;
    col.comment = c.comment.clone();
    if c.identity == "a" || c.identity == "d" {
        col.identity = true;
    }
    if !c.generated.is_empty() {
        notes.push(diag(
            Severity::Warning,
            codes::NOT_IMPORTED,
            "a generated column's expression is not imported (the model cannot express it)".into(),
            Some(id_path),
        ));
    } else if let Some(text) = &c.default {
        match &c.seq {
            Some(_) if c.seq_owned => col.identity = true, // serial
            Some(seq) => col.default = Some(SourceDefault::Sequence { name: seq.clone() }),
            None => col.default = Some(default_value(text, &col.ty, schema)),
        }
    }
    if col.identity {
        col.nullable = false;
    }
    (col, notes)
}

/// A default as `pg_get_expr` prints it: literals carry a cast
/// (`'new'::order_status`), which the DDL form does not.
fn default_value(text: &str, ty: &str, schema: &str) -> SourceDefault {
    let mut t = text.trim();
    let bare;
    if let Some(rest) = t.strip_prefix('\'') {
        let mut end = None;
        let b = rest.as_bytes();
        let mut i = 0;
        while i < b.len() {
            if b[i] == b'\'' {
                if b.get(i + 1) == Some(&b'\'') {
                    i += 2;
                    continue;
                }
                end = Some(i);
                break;
            }
            i += 1;
        }
        if let Some(end) = end {
            let after = &rest[end + 1..];
            if after.starts_with("::") && !after.contains('\'') {
                let inner = &rest[..end];
                let numeric = matches!(ty, "integer" | "decimal" | "float");
                if numeric && inner.parse::<f64>().is_ok() {
                    bare = inner.to_string();
                } else {
                    bare = format!("'{inner}'");
                }
                t = bare.as_str();
            }
        }
    }
    default_from_text(t, schema)
}

/// `CHECK ((total > 0))` as the bare expression `total > 0`.
fn check_expression(def: &str) -> String {
    let Some(inner) = def
        .strip_prefix("CHECK (")
        .and_then(|d| d.strip_suffix(')'))
    else {
        return def.to_string();
    };
    let wrapped = inner.starts_with('(') && {
        let mut depth = 0;
        let mut closes_at_end = true;
        for (i, ch) in inner.char_indices() {
            match ch {
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    if depth == 0 && i != inner.len() - 1 {
                        closes_at_end = false;
                        break;
                    }
                }
                _ => {}
            }
        }
        closes_at_end
    };
    if wrapped {
        inner[1..inner.len() - 1].to_string()
    } else {
        inner.to_string()
    }
}

fn action(code: &str) -> Option<String> {
    match code {
        "r" => Some("restrict".into()),
        "c" => Some("cascade".into()),
        "n" => Some("set_null".into()),
        "d" => Some("set_default".into()),
        _ => None, // 'a': NO ACTION, the default
    }
}

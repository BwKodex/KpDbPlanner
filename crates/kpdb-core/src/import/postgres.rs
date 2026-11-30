//! PostgreSQL DDL reader. The text is split into statements by a small
//! lexer-aware splitter (so every statement keeps its file and line), and
//! each statement is parsed on its own with `sqlparser`: one failure is a
//! Diagnostic, never the end of the import.

use sqlparser::ast::{
    AlterTableOperation, ColumnDef, ColumnOption, CommentObject, Expr, Ident, ObjectName,
    SequenceOptions, Statement, TableConstraint, UnaryOperator, UserDefinedTypeRepresentation,
    Value,
};
use sqlparser::dialect::PostgreSqlDialect;
use sqlparser::parser::Parser;

use super::codes;
use super::model::*;
use super::{ReadResult, SqlFile};
use crate::diagnostic::{Diagnostic, Severity};

pub const DIALECT: &str = "postgresql";

/// Schema of an unqualified name (PostgreSQL's default `search_path`).
const DEFAULT_SCHEMA: &str = "public";

/// One statement of a file, with where it starts.
struct Stmt<'a> {
    file: &'a str,
    /// 1-based line where `text` begins (leading comments included).
    base: u32,
    /// 1-based line of the statement's first token.
    line: u32,
    text: String,
}

pub fn read(files: &[SqlFile]) -> ReadResult {
    let mut cx = Reader::default();
    let mut parsed: Vec<(String, u32, String, Statement)> = Vec::new();
    for f in files {
        cx.schema = DEFAULT_SCHEMA.to_string();
        for s in split_statements(&f.path, &f.text) {
            if let Some(schema) = search_path(&s.text) {
                cx.schema = schema;
                continue;
            }
            if s.text.trim_start().starts_with('\\') {
                continue;
            }
            match Parser::parse_sql(&PostgreSqlDialect {}, &s.text) {
                Ok(stmts) => {
                    for st in stmts {
                        parsed.push((s.file.to_string(), s.line, cx.schema.clone(), st));
                    }
                }
                Err(e) => cx.parse_failed(&s, &e.to_string()),
            }
        }
    }
    cx.finish(parsed)
}

#[derive(Default)]
struct Reader {
    schema: String,
    /// Columns of a type the mapping does not know: (table, column, file,
    /// line, type text). An enum defined in the files settles them.
    pending_types: Vec<(QualName, String, String, u32, String)>,
    objects: Vec<SourceObject>,
    diagnostics: Vec<Diagnostic>,
}

fn diag(
    severity: Severity,
    code: &'static str,
    message: String,
    file: &str,
    line: u32,
    id_path: Option<String>,
) -> Diagnostic {
    Diagnostic {
        severity,
        code,
        message,
        file: Some(file.to_string()),
        line: Some(line),
        id_path,
    }
}

impl Reader {
    fn parse_failed(&mut self, s: &Stmt<'_>, err: &str) {
        // sqlparser reports "... at Line: L, Column: C" relative to the
        // statement; turn L into a line of the file.
        let line = err
            .rsplit_once("Line: ")
            .and_then(|(_, rest)| {
                rest.split(|c: char| !c.is_ascii_digit())
                    .next()?
                    .parse::<u32>()
                    .ok()
            })
            .map_or(s.line, |l| s.base + l - 1);
        let msg = err.strip_prefix("sql parser error: ").unwrap_or(err);
        // the position is relative to the statement; the Diagnostic has the real line
        let msg = msg
            .rsplit_once(" at Line: ")
            .map_or(msg, |(m, _)| m)
            .to_string();
        self.diagnostics.push(diag(
            Severity::Error,
            codes::PARSE_FAILED,
            format!("cannot parse statement: {msg}"),
            s.file,
            line,
            None,
        ));
    }

    fn finish(mut self, parsed: Vec<(String, u32, String, Statement)>) -> ReadResult {
        // Definitions first, so ALTER, CREATE INDEX and COMMENT may come in
        // any order relative to them.
        for (file, line, schema, st) in &parsed {
            self.schema = schema.clone();
            self.define(file, *line, st);
        }
        for (file, line, schema, st) in &parsed {
            self.schema = schema.clone();
            self.amend(file, *line, st);
        }
        self.settle_types();
        for (file, line, _, st) in &parsed {
            if let Some(what) = unmodelled_kind(st) {
                self.unmodelled(file, *line, &what);
            }
        }
        self.diagnostics
            .sort_by(|a, b| (&a.file, a.line).cmp(&(&b.file, b.line)));
        ReadResult {
            model: SourceModel {
                objects: self.objects,
            },
            diagnostics: self.diagnostics,
        }
    }

    fn qual(&self, name: &ObjectName) -> QualName {
        let parts: Vec<String> = name
            .0
            .iter()
            .filter_map(|p| p.as_ident())
            .map(ident)
            .collect();
        match parts.as_slice() {
            [n] => QualName::new(Some(&self.schema), n),
            [.., s, n] => QualName::new(Some(s), n),
            [] => QualName::new(Some(&self.schema), ""),
        }
    }

    fn define(&mut self, file: &str, line: u32, st: &Statement) {
        match st {
            Statement::CreateType {
                name,
                representation: Some(UserDefinedTypeRepresentation::Enum { labels }),
            } => {
                self.objects.push(SourceObject {
                    name: self.qual(name),
                    comment: None,
                    body: ObjectBody::Enum {
                        values: labels.iter().map(|l| l.value.clone()).collect(),
                    },
                });
                return;
            }
            Statement::CreateSequence {
                name,
                sequence_options,
                ..
            } => {
                let num = |e: &Expr| e.to_string().parse::<i64>().ok();
                let (mut start, mut increment, mut min_value, mut max_value, mut cycle) =
                    (None, None, None, None, None);
                for o in sequence_options {
                    match o {
                        SequenceOptions::StartWith(e, _) => start = num(e),
                        SequenceOptions::IncrementBy(e, _) => increment = num(e),
                        SequenceOptions::MinValue(e) => min_value = e.as_ref().and_then(num),
                        SequenceOptions::MaxValue(e) => max_value = e.as_ref().and_then(num),
                        SequenceOptions::Cycle(no) => cycle = Some(!*no),
                        _ => {}
                    }
                }
                self.objects.push(SourceObject {
                    name: self.qual(name),
                    comment: None,
                    body: ObjectBody::Sequence {
                        start,
                        increment,
                        min_value,
                        max_value,
                        cycle,
                    },
                });
                return;
            }
            Statement::CreateView(cv) => {
                let mut depends_on: Vec<QualName> = Vec::new();
                let schema = self.schema.clone();
                let _ = sqlparser::ast::visit_relations(&*cv.query, |n| {
                    let parts: Vec<String> =
                        n.0.iter().filter_map(|p| p.as_ident()).map(ident).collect();
                    let q = match parts.as_slice() {
                        [x] => QualName::new(Some(&schema), x),
                        [.., sc, x] => QualName::new(Some(sc), x),
                        [] => return std::ops::ControlFlow::<()>::Continue(()),
                    };
                    if !depends_on.contains(&q) {
                        depends_on.push(q);
                    }
                    std::ops::ControlFlow::<()>::Continue(())
                });
                self.objects.push(SourceObject {
                    name: self.qual(&cv.name),
                    comment: None,
                    body: ObjectBody::View(SourceView {
                        definition: Some(cv.query.to_string()),
                        depends_on,
                    }),
                });
                return;
            }
            _ => {}
        }
        if let Statement::CreateTable(ct) = st {
            if ct.query.is_some() || ct.like.is_some() || ct.partition_of.is_some() {
                self.unmodelled(file, line, "CREATE TABLE ... AS / LIKE / PARTITION OF");
                return;
            }
            let name = self.qual(&ct.name);
            let mut table = SourceTable::default();
            for c in &ct.columns {
                self.column(&mut table, &name, c, file, line);
            }
            for c in &ct.constraints {
                self.table_constraint(&mut table, c, None);
            }
            self.objects.push(SourceObject {
                name,
                comment: None,
                body: ObjectBody::Table(table),
            });
        }
    }

    fn settle_types(&mut self) {
        for (table, col, file, line, ty_text) in std::mem::take(&mut self.pending_types) {
            let user = self
                .table_mut(&table)
                .and_then(|t| t.columns.get(&col))
                .and_then(|c| c.user_type.clone());
            let is_enum = user.as_ref().is_some_and(|u| {
                self.objects
                    .iter()
                    .any(|o| &o.name == u && matches!(o.body, ObjectBody::Enum { .. }))
            });
            let column = self.table_mut(&table).and_then(|t| t.columns.get_mut(&col));
            if is_enum {
                if let Some(c) = column {
                    c.ty = "enum".into();
                    c.native = None;
                }
            } else {
                if let Some(c) = column {
                    c.user_type = None;
                }
                self.diagnostics.push(diag(
                    Severity::Warning,
                    codes::UNKNOWN_TYPE,
                    format!(
                        "type `{ty_text}` is not modelled; imported as a string with the native type"
                    ),
                    &file,
                    line,
                    Some(format!("{}.{col}", table.name)),
                ));
            }
        }
    }

    fn table_mut(&mut self, name: &QualName) -> Option<&mut SourceTable> {
        self.objects
            .iter_mut()
            .find(|o| &o.name == name)
            .and_then(|o| match &mut o.body {
                ObjectBody::Table(t) => Some(t),
                _ => None,
            })
    }

    fn unknown_ref(&mut self, file: &str, line: u32, what: &str) {
        self.diagnostics.push(diag(
            Severity::Warning,
            codes::UNKNOWN_REFERENCE,
            format!("{what} is not defined in the imported files; statement skipped"),
            file,
            line,
            None,
        ));
    }

    /// Statements that change an object defined elsewhere.
    fn amend(&mut self, file: &str, line: u32, st: &Statement) {
        match st {
            Statement::AlterTable(at) => {
                let name = self.qual(&at.name);
                for op in &at.operations {
                    if let AlterTableOperation::AddConstraint { constraint, .. } = op {
                        let mut table = match self.table_mut(&name) {
                            Some(t) => std::mem::take(t),
                            None => {
                                self.unknown_ref(
                                    file,
                                    line,
                                    &format!("table `{}`", name.display()),
                                );
                                continue;
                            }
                        };
                        self.table_constraint(&mut table, constraint, None);
                        *self.table_mut(&name).expect("just found") = table;
                    }
                }
            }
            Statement::CreateIndex(ci) => {
                let name = self.qual(&ci.table_name);
                let columns: Option<Vec<String>> = ci
                    .columns
                    .iter()
                    .map(|c| index_column(&c.column.expr))
                    .collect();
                let (Some(columns), None) = (columns, &ci.predicate) else {
                    self.unmodelled(file, line, "an expression or partial index");
                    return;
                };
                match self.table_mut(&name) {
                    Some(t) => t.indexes.push(SourceIndex {
                        name: ci
                            .name
                            .as_ref()
                            .and_then(|n| n.0.last()?.as_ident())
                            .map(ident),
                        columns,
                        unique: ci.unique,
                    }),
                    None => self.unknown_ref(file, line, &format!("table `{}`", name.display())),
                }
            }
            Statement::Comment {
                object_type,
                object_name,
                comment,
                ..
            } => self.comment(file, line, object_type, object_name, comment.clone()),
            _ => {}
        }
    }

    fn comment(
        &mut self,
        file: &str,
        line: u32,
        kind: &CommentObject,
        name: &ObjectName,
        text: Option<String>,
    ) {
        match kind {
            CommentObject::Table
            | CommentObject::View
            | CommentObject::MaterializedView
            | CommentObject::Sequence
            | CommentObject::Type => {
                let q = self.qual(name);
                match self.objects.iter_mut().find(|o| o.name == q) {
                    Some(o) => o.comment = text,
                    None => self.unknown_ref(file, line, &format!("`{}`", q.display())),
                }
            }
            CommentObject::Column => {
                // table.column, optionally schema-qualified
                let mut parts = name.clone();
                let Some(col) = parts.0.pop().and_then(|p| p.as_ident().map(ident)) else {
                    return;
                };
                let q = self.qual(&parts);
                match self.table_mut(&q).and_then(|t| t.columns.get_mut(&col)) {
                    Some(c) => c.comment = text,
                    None => {
                        self.unknown_ref(file, line, &format!("column `{}.{col}`", q.display()))
                    }
                }
            }
            _ => {}
        }
    }

    fn unmodelled(&mut self, file: &str, line: u32, what: &str) {
        self.diagnostics.push(diag(
            Severity::Warning,
            codes::NOT_IMPORTED,
            format!("{what} is not imported (the model cannot express it)"),
            file,
            line,
            None,
        ));
    }

    fn column(
        &mut self,
        table: &mut SourceTable,
        tname: &QualName,
        c: &ColumnDef,
        file: &str,
        line: u32,
    ) {
        let cname = ident(&c.name);
        let ty_text = c.data_type.to_string();
        let mut col = SourceColumn::new("string");
        let mut mapped = map_type(&ty_text);
        mapped.apply(&mut col);
        if mapped.unknown {
            // Might be an enum defined later in the files: settled in `finish`.
            let plain = !ty_text.is_empty()
                && ty_text
                    .chars()
                    .all(|c| c.is_alphanumeric() || c == '_' || c == '.');
            if plain {
                let mut parts = ty_text.rsplitn(2, '.');
                let n = parts.next().unwrap_or_default().to_lowercase();
                let sch = parts
                    .next()
                    .map_or_else(|| self.schema.clone(), str::to_lowercase);
                col.user_type = Some(QualName::new(Some(&sch), &n));
            }
            self.pending_types.push((
                tname.clone(),
                cname.clone(),
                file.to_string(),
                line,
                ty_text.clone(),
            ));
        }
        for o in &c.options {
            match &o.option {
                ColumnOption::NotNull => col.nullable = false,
                ColumnOption::Null => col.nullable = true,
                ColumnOption::PrimaryKey(_) => {
                    col.nullable = false;
                    table.primary_key = vec![cname.clone()];
                }
                ColumnOption::Default(e) => col.default = Some(self.column_default(e)),
                ColumnOption::Generated {
                    generation_expr: None,
                    ..
                } => {
                    mapped.serial = true; // GENERATED ... AS IDENTITY
                }
                ColumnOption::Unique(u) => {
                    let mut u = u.clone();
                    u.name = u.name.or_else(|| o.name.clone());
                    let c = TableConstraint::Unique(u);
                    self.table_constraint(table, &c, Some(&cname));
                }
                ColumnOption::ForeignKey(f) => {
                    let mut f = f.clone();
                    f.name = f.name.or_else(|| o.name.clone());
                    let c = TableConstraint::ForeignKey(f);
                    self.table_constraint(table, &c, Some(&cname));
                }
                ColumnOption::Check(k) => {
                    let mut k = k.clone();
                    k.name = k.name.or_else(|| o.name.clone());
                    let c = TableConstraint::Check(k);
                    self.table_constraint(table, &c, Some(&cname));
                }
                _ => {}
            }
        }
        if mapped.serial {
            col.identity = true;
            col.nullable = false;
        }
        table.columns.insert(cname, col);
    }

    fn column_default(&self, e: &Expr) -> SourceDefault {
        let text = e.to_string();
        if text.to_lowercase().starts_with("nextval(") {
            if let Some(name) = text.split('\'').nth(1) {
                let mut parts = name.rsplitn(2, '.');
                let n = parts
                    .next()
                    .unwrap_or_default()
                    .trim_matches('"')
                    .to_string();
                let sch = parts
                    .next()
                    .map_or_else(|| self.schema.clone(), |s| s.trim_matches('"').to_string());
                return SourceDefault::Sequence {
                    name: QualName::new(Some(&sch), &n),
                };
            }
        }
        match e {
            Expr::Value(v) => value_default(&v.value).unwrap_or_else(|| expression(e)),
            Expr::UnaryOp {
                op: UnaryOperator::Minus,
                expr,
            } => match expr.as_ref() {
                Expr::Value(v) => match &v.value {
                    Value::Number(n, _) => number(&format!("-{n}")),
                    _ => expression(e),
                },
                _ => expression(e),
            },
            _ => expression(e),
        }
    }

    /// Add a constraint to `table`. `column` is the column an inline
    /// constraint was written on (it names the columns when none are listed).
    fn table_constraint(
        &mut self,
        table: &mut SourceTable,
        c: &TableConstraint,
        column: Option<&str>,
    ) {
        let cols = |list: &[sqlparser::ast::IndexColumn]| -> Vec<String> {
            if list.is_empty() {
                column.map(String::from).into_iter().collect()
            } else {
                list.iter()
                    .filter_map(|c| index_column(&c.column.expr))
                    .collect()
            }
        };
        match c {
            TableConstraint::PrimaryKey(pk) => {
                table.primary_key = cols(&pk.columns);
                for k in &table.primary_key {
                    if let Some(col) = table.columns.get_mut(k) {
                        col.nullable = false;
                    }
                }
            }
            TableConstraint::Unique(u) => table.unique.push(SourceUnique {
                name: u.name.as_ref().map(ident),
                columns: cols(&u.columns),
            }),
            TableConstraint::Check(k) => table.checks.push(SourceCheck {
                name: k.name.as_ref().map(ident),
                expression: k.expr.to_string(),
            }),
            TableConstraint::ForeignKey(f) => {
                let columns = if f.columns.is_empty() {
                    column.map(String::from).into_iter().collect()
                } else {
                    f.columns.iter().map(ident).collect()
                };
                table.foreign_keys.push(SourceForeignKey {
                    name: f.name.as_ref().map(ident),
                    columns,
                    references: self.qual(&f.foreign_table),
                    references_columns: f.referred_columns.iter().map(ident).collect(),
                    on_delete: f.on_delete.as_ref().map(action),
                    on_update: f.on_update.as_ref().map(action),
                });
            }
            _ => {}
        }
    }
}

/// What a statement is called in the report when the importer does not
/// handle it; `None` for handled statements and harmless ones (session
/// settings, transactions, ownership, data).
fn unmodelled_kind(st: &Statement) -> Option<String> {
    use AlterTableOperation as Op;
    match st {
        Statement::CreateView(_)
        | Statement::CreateIndex(_)
        | Statement::Comment { .. }
        | Statement::CreateSequence { .. } => return None,
        Statement::CreateType {
            representation: Some(UserDefinedTypeRepresentation::Enum { .. }),
            ..
        } => return None,
        Statement::CreateTable(ct)
            if ct.query.is_none() && ct.like.is_none() && ct.partition_of.is_none() =>
        {
            return None
        }
        Statement::AlterTable(at)
            if at
                .operations
                .iter()
                .all(|o| matches!(o, Op::AddConstraint { .. } | Op::OwnerTo { .. })) =>
        {
            return None
        }
        _ => {}
    }
    let text = st.to_string();
    let upper = text.to_uppercase();
    let first = upper.split_whitespace().next().unwrap_or_default();
    if matches!(
        first,
        "SET" | "SELECT" | "BEGIN" | "COMMIT" | "START" | "COPY" | "RESET" | "ANALYZE" | "VACUUM"
    ) || upper.contains(" OWNER TO ")
        || upper.contains(" OWNED BY ")
        || upper.starts_with("CREATE SCHEMA")
    {
        return None;
    }
    let words: Vec<&str> = upper
        .split_whitespace()
        .filter(|w| !matches!(*w, "IF" | "NOT" | "EXISTS" | "OR" | "REPLACE"))
        .take_while(|w| w.chars().all(|c| c.is_ascii_alphabetic()))
        .take(2)
        .collect();
    Some(words.join(" "))
}

fn action(a: &sqlparser::ast::ReferentialAction) -> String {
    use sqlparser::ast::ReferentialAction as R;
    match a {
        R::Restrict => "restrict",
        R::Cascade => "cascade",
        R::SetNull => "set_null",
        R::NoAction => "no_action",
        R::SetDefault => "set_default",
    }
    .to_string()
}

fn ident(i: &Ident) -> String {
    if i.quote_style.is_some() {
        i.value.clone()
    } else {
        i.value.to_lowercase()
    }
}

fn index_column(e: &Expr) -> Option<String> {
    match e {
        Expr::Identifier(i) => Some(ident(i)),
        _ => None,
    }
}

fn expression(e: &Expr) -> SourceDefault {
    SourceDefault::Expression {
        text: e.to_string(),
    }
}

fn number(n: &str) -> SourceDefault {
    match n.parse::<i64>() {
        Ok(value) => SourceDefault::Int { value },
        Err(_) => match n.parse::<f64>() {
            Ok(value) => SourceDefault::Float { value },
            Err(_) => SourceDefault::Expression {
                text: n.to_string(),
            },
        },
    }
}

fn value_default(v: &Value) -> Option<SourceDefault> {
    match v {
        Value::Number(n, _) => Some(number(n)),
        Value::Boolean(b) => Some(SourceDefault::Bool { value: *b }),
        Value::SingleQuotedString(s) => Some(SourceDefault::Str { value: s.clone() }),
        _ => None,
    }
}

/// The result of mapping a PostgreSQL type to a Logical type.
#[derive(Default)]
struct Mapped {
    ty: &'static str,
    bits: Option<u32>,
    length: Option<u32>,
    precision: Option<u32>,
    scale: Option<u32>,
    timezone: Option<bool>,
    native: Option<String>,
    serial: bool,
    unknown: bool,
}

impl Mapped {
    fn apply(&self, c: &mut SourceColumn) {
        c.ty = self.ty.to_string();
        c.bits = self.bits;
        c.length = self.length;
        c.precision = self.precision;
        c.scale = self.scale;
        c.timezone = self.timezone;
        c.native = self.native.clone();
    }
}

/// Map the text of a type (as `sqlparser` prints it) to a Logical type.
fn map_type(text: &str) -> Mapped {
    let t = text.to_lowercase().replace('"', "");
    let t = t.trim();
    let (base, args) = match t.split_once('(') {
        Some((b, rest)) => {
            let (inside, after) = rest.split_once(')').unwrap_or((rest, ""));
            let args: Vec<u32> = inside
                .split(',')
                .filter_map(|a| a.trim().parse().ok())
                .collect();
            (format!("{}{}", b.trim(), after).trim().to_string(), args)
        }
        None => (t.to_string(), Vec::new()),
    };
    let base = base.as_str();
    let m = |ty: &'static str| Mapped {
        ty,
        ..Mapped::default()
    };
    if base.ends_with("[]") || base.starts_with("array") {
        return Mapped {
            native: Some(t.to_string()),
            unknown: true,
            ..m("string")
        };
    }
    match base {
        "boolean" | "bool" => m("boolean"),
        "smallint" | "int2" => Mapped {
            bits: Some(16),
            ..m("integer")
        },
        "smallserial" | "serial2" => Mapped {
            bits: Some(16),
            serial: true,
            ..m("integer")
        },
        "int" | "integer" | "int4" => Mapped {
            bits: Some(32),
            ..m("integer")
        },
        "serial" | "serial4" => Mapped {
            bits: Some(32),
            serial: true,
            ..m("integer")
        },
        "bigint" | "int8" => Mapped {
            bits: Some(64),
            ..m("integer")
        },
        "bigserial" | "serial8" => Mapped {
            bits: Some(64),
            serial: true,
            ..m("integer")
        },
        "numeric" | "decimal" => Mapped {
            precision: args.first().copied(),
            scale: args.get(1).copied(),
            ..m("decimal")
        },
        "real" | "float4" => Mapped {
            bits: Some(32),
            ..m("float")
        },
        "double precision" | "float8" => Mapped {
            bits: Some(64),
            ..m("float")
        },
        "float" => Mapped {
            bits: Some(if args.first().is_some_and(|p| *p <= 24) {
                32
            } else {
                64
            }),
            ..m("float")
        },
        "text" | "name" => m("string"),
        "varchar" | "character varying" => Mapped {
            length: args.first().copied(),
            ..m("string")
        },
        "char" | "character" | "bpchar" => Mapped {
            length: Some(args.first().copied().unwrap_or(1)),
            native: Some(t.to_string()),
            ..m("string")
        },
        "bytea" => m("binary"),
        "date" => m("date"),
        "time" | "time without time zone" => Mapped {
            timezone: Some(false),
            ..m("time")
        },
        "timetz" | "time with time zone" => Mapped {
            timezone: Some(true),
            ..m("time")
        },
        "timestamp" | "timestamp without time zone" => Mapped {
            timezone: Some(false),
            ..m("datetime")
        },
        "timestamptz" | "timestamp with time zone" => Mapped {
            timezone: Some(true),
            ..m("datetime")
        },
        "uuid" => m("uuid"),
        "json" => m("json"),
        "jsonb" => Mapped {
            native: Some("jsonb".into()),
            ..m("json")
        },
        _ => Mapped {
            native: Some(t.to_string()),
            unknown: true,
            ..m("string")
        },
    }
}

/// `SET search_path = a, b` / `TO a`: the first schema listed.
fn search_path(text: &str) -> Option<String> {
    let t = text.trim();
    let upper = t.to_uppercase();
    let rest = upper.strip_prefix("SET ")?.trim_start();
    let rest = rest
        .strip_prefix("LOCAL ")
        .or_else(|| rest.strip_prefix("SESSION "))
        .unwrap_or(rest)
        .trim_start();
    let rest = rest.strip_prefix("SEARCH_PATH")?;
    let value = rest.trim_start().trim_start_matches(['=', ' ']);
    let value = value
        .strip_prefix("TO ")
        .or_else(|| value.strip_prefix("to "))
        .unwrap_or(value);
    // Take the original-case text for the first schema name.
    let offset = t.len() - value.len().min(t.len());
    let first = t[offset.min(t.len())..]
        .split(',')
        .next()?
        .trim()
        .trim_matches(['\'', '"'])
        .to_string();
    if first.is_empty() || first == "\"\"" {
        Some(DEFAULT_SCHEMA.to_string())
    } else {
        Some(first)
    }
}

/// Split SQL text into statements at top-level semicolons, ignoring those
/// inside strings, quoted identifiers, dollar quotes and comments. Comment-
/// only and empty statements are dropped; `COPY ... FROM stdin` data blocks
/// are skipped. Each statement records the line of its first token.
fn split_statements<'a>(file: &'a str, text: &str) -> Vec<Stmt<'a>> {
    let chars: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut cur_line: Option<u32> = None;
    let mut base = 1u32;
    let mut line = 1u32;
    let mut i = 0;
    let mut significant = false;
    macro_rules! bump {
        ($c:expr) => {{
            if $c == '\n' {
                line += 1;
            }
        }};
    }
    while i < chars.len() {
        let c = chars[i];
        let next = chars.get(i + 1).copied();
        // comments
        if c == '-' && next == Some('-') {
            while i < chars.len() && chars[i] != '\n' {
                cur.push(chars[i]);
                i += 1;
            }
            continue;
        }
        if c == '/' && next == Some('*') {
            let mut depth = 0;
            while i < chars.len() {
                if chars[i] == '/' && chars.get(i + 1) == Some(&'*') {
                    depth += 1;
                    cur.push_str("/*");
                    i += 2;
                } else if chars[i] == '*' && chars.get(i + 1) == Some(&'/') {
                    depth -= 1;
                    cur.push_str("*/");
                    i += 2;
                    if depth == 0 {
                        break;
                    }
                } else {
                    bump!(chars[i]);
                    cur.push(chars[i]);
                    i += 1;
                }
            }
            continue;
        }
        if !c.is_whitespace() && cur_line.is_none() {
            cur_line = Some(line);
        }
        match c {
            ';' => {
                let stmt = std::mem::take(&mut cur);
                let l = cur_line.take();
                significant = false;
                i += 1;
                if let Some(l) = l {
                    let skip_copy = is_copy_stdin(&stmt);
                    out.push(Stmt {
                        file,
                        base,
                        line: l,
                        text: stmt,
                    });
                    if skip_copy {
                        // rest of the COPY line, then data lines until `\.`
                        while i < chars.len() && chars[i] != '\n' {
                            i += 1;
                        }
                        if i < chars.len() {
                            i += 1;
                            line += 1;
                        }
                        while i < chars.len() {
                            let mut end = i;
                            while end < chars.len() && chars[end] != '\n' {
                                end += 1;
                            }
                            let l: String = chars[i..end].iter().collect();
                            i = (end + 1).min(chars.len());
                            if end < chars.len() {
                                line += 1;
                            }
                            if l.trim() == "\\." {
                                break;
                            }
                        }
                    }
                }
                base = line;
                continue;
            }
            '\'' | '"' => {
                // E'..' strings allow backslash escapes
                let escape = c == '\''
                    && i > 0
                    && matches!(chars[i - 1], 'e' | 'E')
                    && (i < 2 || !chars[i - 2].is_alphanumeric());
                cur.push(c);
                i += 1;
                while i < chars.len() {
                    let d = chars[i];
                    bump!(d);
                    cur.push(d);
                    i += 1;
                    if escape && d == '\\' && i < chars.len() {
                        bump!(chars[i]);
                        cur.push(chars[i]);
                        i += 1;
                    } else if d == c {
                        if chars.get(i) == Some(&c) {
                            cur.push(c);
                            i += 1;
                        } else {
                            break;
                        }
                    }
                }
                significant = true;
                continue;
            }
            '$' => {
                // dollar quote: $tag$ ... $tag$
                let mut j = i + 1;
                while j < chars.len() && (chars[j].is_alphanumeric() || chars[j] == '_') {
                    j += 1;
                }
                let prev_ident = i > 0 && (chars[i - 1].is_alphanumeric() || chars[i - 1] == '_');
                if j < chars.len() && chars[j] == '$' && !prev_ident {
                    let tag: Vec<char> = chars[i..=j].to_vec();
                    for &d in &tag {
                        cur.push(d);
                    }
                    i = j + 1;
                    while i < chars.len() {
                        if chars[i..].starts_with(&tag) {
                            for &d in &tag {
                                cur.push(d);
                            }
                            i += tag.len();
                            break;
                        }
                        bump!(chars[i]);
                        cur.push(chars[i]);
                        i += 1;
                    }
                    significant = true;
                    continue;
                }
            }
            _ => {}
        }
        if !c.is_whitespace() {
            significant = true;
        }
        bump!(c);
        cur.push(c);
        i += 1;
    }
    if significant {
        if let Some(l) = cur_line {
            out.push(Stmt {
                file,
                base,
                line: l,
                text: cur,
            });
        }
    }
    out
}

fn is_copy_stdin(stmt: &str) -> bool {
    let u = stmt.trim_start().to_uppercase();
    u.starts_with("COPY ") && u.contains("FROM STDIN")
}

/// What [`apply_native_type`] learned besides the Logical type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TypeMapping {
    /// The type is not modelled: the column is a string with the native type.
    pub unknown: bool,
    /// The type is a `serial` family type (an identity column).
    pub serial: bool,
}

/// For live readers (`kpdb-introspect`): map a type as PostgreSQL prints it
/// (`format_type`, e.g. `character varying(20)`) onto `col`, with the same
/// rules as the DDL reader so both give the same Project.
pub fn apply_native_type(text: &str, col: &mut SourceColumn) -> TypeMapping {
    let m = map_type(text);
    m.apply(col);
    TypeMapping {
        unknown: m.unknown,
        serial: m.serial,
    }
}

/// For live readers: a column default as `pg_get_expr` prints it, read with
/// the DDL reader's rules. `schema` qualifies an unqualified `nextval` name.
pub fn default_from_text(text: &str, schema: &str) -> SourceDefault {
    let parsed = Parser::new(&PostgreSqlDialect {})
        .try_with_sql(text)
        .and_then(|mut p| p.parse_expr());
    let reader = Reader {
        schema: schema.to_string(),
        ..Reader::default()
    };
    match parsed {
        Ok(e) => reader.column_default(&e),
        Err(_) => SourceDefault::Expression {
            text: text.to_string(),
        },
    }
}

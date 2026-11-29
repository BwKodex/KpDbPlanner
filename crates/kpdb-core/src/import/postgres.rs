//! PostgreSQL DDL reader. The text is split into statements by a small
//! lexer-aware splitter (so every statement keeps its file and line), and
//! each statement is parsed on its own with `sqlparser`: one failure is a
//! Diagnostic, never the end of the import.


use sqlparser::ast::{
    ColumnDef, ColumnOption, Expr, Ident, ObjectName, Statement, TableConstraint, UnaryOperator,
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
                        parsed.push((s.file.to_string(), s.line, s.text.clone(), st));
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
        let msg = err
            .strip_prefix("sql parser error: ")
            .unwrap_or(err)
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
        for (file, line, text, st) in &parsed {
            self.define(file, *line, text, st);
        }
        for (file, line, text, st) in &parsed {
            self.amend(file, *line, text, st);
        }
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

    fn define(&mut self, file: &str, line: u32, _text: &str, st: &Statement) {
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
                self.table_constraint(&mut table, c);
            }
            self.objects.push(SourceObject {
                name,
                comment: None,
                body: ObjectBody::Table(table),
            });
        }
    }

    fn amend(&mut self, _file: &str, _line: u32, _text: &str, _st: &Statement) {}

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

    fn column(&mut self, table: &mut SourceTable, tname: &QualName, c: &ColumnDef, file: &str, line: u32) {
        let cname = ident(&c.name);
        let ty_text = c.data_type.to_string();
        let mut col = SourceColumn::new("string");
        let mapped = map_type(&ty_text);
        mapped.apply(&mut col);
        if mapped.unknown {
            self.diagnostics.push(diag(
                Severity::Warning,
                codes::UNKNOWN_TYPE,
                format!(
                    "type `{ty_text}` is not modelled; imported as a string with the native type"
                ),
                file,
                line,
                Some(format!("{}.{cname}", tname.name)),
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

    fn table_constraint(&mut self, table: &mut SourceTable, c: &TableConstraint) {
        if let TableConstraint::PrimaryKey(pk) = c {
            table.primary_key = pk
                .columns
                .iter()
                .filter_map(|c| index_column(&c.column.expr))
                .collect();
            for k in &table.primary_key {
                if let Some(col) = table.columns.get_mut(k) {
                    col.nullable = false;
                }
            }
        }
    }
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
            Err(_) => SourceDefault::Expression { text: n.to_string() },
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
        "smallint" | "int2" => Mapped { bits: Some(16), ..m("integer") },
        "smallserial" | "serial2" => Mapped { bits: Some(16), serial: true, ..m("integer") },
        "int" | "integer" | "int4" => Mapped { bits: Some(32), ..m("integer") },
        "serial" | "serial4" => Mapped { bits: Some(32), serial: true, ..m("integer") },
        "bigint" | "int8" => Mapped { bits: Some(64), ..m("integer") },
        "bigserial" | "serial8" => Mapped { bits: Some(64), serial: true, ..m("integer") },
        "numeric" | "decimal" => Mapped {
            precision: args.first().copied(),
            scale: args.get(1).copied(),
            ..m("decimal")
        },
        "real" | "float4" => Mapped { bits: Some(32), ..m("float") },
        "double precision" | "float8" => Mapped { bits: Some(64), ..m("float") },
        "float" => Mapped {
            bits: Some(if args.first().is_some_and(|p| *p <= 24) { 32 } else { 64 }),
            ..m("float")
        },
        "text" | "name" => m("string"),
        "varchar" | "character varying" => Mapped { length: args.first().copied(), ..m("string") },
        "char" | "character" | "bpchar" => Mapped {
            length: Some(args.first().copied().unwrap_or(1)),
            native: Some(t.to_string()),
            ..m("string")
        },
        "bytea" => m("binary"),
        "date" => m("date"),
        "time" | "time without time zone" => Mapped { timezone: Some(false), ..m("time") },
        "timetz" | "time with time zone" => Mapped { timezone: Some(true), ..m("time") },
        "timestamp" | "timestamp without time zone" => Mapped { timezone: Some(false), ..m("datetime") },
        "timestamptz" | "timestamp with time zone" => Mapped { timezone: Some(true), ..m("datetime") },
        "uuid" => m("uuid"),
        "json" => m("json"),
        "jsonb" => Mapped { native: Some("jsonb".into()), ..m("json") },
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
                    out.push(Stmt { file, base, line: l, text: stmt });
                    if skip_copy {
                        // data lines until `\.`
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
                            if l.trim_end() == "\\." {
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
            out.push(Stmt { file, base, line: l, text: cur });
        }
    }
    out
}

fn is_copy_stdin(stmt: &str) -> bool {
    let u = stmt.trim_start().to_uppercase();
    u.starts_with("COPY ") && u.contains("FROM STDIN")
}


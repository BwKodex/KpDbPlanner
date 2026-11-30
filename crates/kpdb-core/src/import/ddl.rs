//! What the MSSQL, MySQL/MariaDB and SQLite readers share: the statement
//! scanner (configured per dialect), the `sqlparser` driver, and the code
//! that turns parsed statements into a [`SourceModel`]. A dialect module
//! supplies a [`Spec`]: its parser, its syntax, how a type maps to a Logical
//! type, and a `pre` hook that handles statements `sqlparser` cannot (or
//! rewrites them into ones it can, saying so in the report).
//!
//! PostgreSQL has its own reader (`postgres.rs`); its splitter knows dollar
//! quotes and `COPY` data, which none of these dialects have.

use sqlparser::ast::{
    AlterTableOperation, ColumnDef, ColumnOption, CommentDef, CreateTableOptions, Expr, Ident,
    ObjectName, SequenceOptions, SqlOption, Statement, TableConstraint, UnaryOperator, Value,
};
use sqlparser::dialect::Dialect;
use sqlparser::parser::Parser;

use super::codes;
use super::codes_ddl as codes_x;
use super::model::*;
use super::{ReadResult, SqlFile};
use crate::diagnostic::{Diagnostic, Severity};

/// One statement of a file, with where it starts.
pub(super) struct Stmt {
    pub file: String,
    /// 1-based line where `text` begins (leading comments included).
    pub base: u32,
    /// 1-based line of the statement's first token.
    pub line: u32,
    pub text: String,
}

/// What a dialect's `pre` hook decides about a statement.
pub(super) enum Pre {
    /// Parse this text (usually the statement as written).
    Parse(String),
    /// Parse this rewritten text; each note says what was rewritten and why
    /// (a gap in `sqlparser`), and is reported.
    Rewritten {
        sql: String,
        notes: Vec<String>,
        /// Features the rewrite drops, reported as not imported.
        lost: Vec<String>,
        /// Columns the rewrite replaced by a placeholder: (column, the
        /// definition to keep as its native type). The column imports as a
        /// string.
        computed: Vec<(String, String)>,
    },
    /// Nothing to import and nothing to report (session settings, ...).
    Skip,
    /// The statement switches the default schema (`USE db`).
    Use(String),
    /// Not parsed; listed in the report as a feature the model cannot hold.
    Unmodelled(String),
    /// A comment kept outside the DDL itself (MSSQL extended properties).
    Describe {
        schema: Option<String>,
        table: String,
        column: Option<String>,
        text: String,
    },
}

/// How a dialect writes things the scanner must not look inside.
#[derive(Default)]
pub(super) struct Syntax {
    /// `# comment` to end of line.
    pub hash_comment: bool,
    /// `/* /* */ */` nests.
    pub nested_comments: bool,
    /// `\'` escapes inside `'...'` and `"..."`.
    pub backslash_escapes: bool,
    /// `[quoted identifiers]`.
    pub brackets: bool,
    /// `` `quoted identifiers` ``.
    pub backticks: bool,
    /// A line holding only `GO` ends a batch.
    pub go_batches: bool,
    /// `DELIMITER x` client command changes the terminator.
    pub delimiter_command: bool,
    /// Where `;` does not end a statement.
    pub bodies: Bodies,
}

#[derive(Default, Clone, Copy, PartialEq)]
pub(super) enum Bodies {
    #[default]
    None,
    /// Routine and trigger bodies run to the next `GO` (T-SQL).
    UntilGo,
    /// `CREATE TRIGGER ... BEGIN ...; END;` (SQLite).
    BeginEnd,
}

pub(super) struct Spec {
    pub dialect: &'static dyn Dialect,
    pub syntax: Syntax,
    /// Schema of an unqualified name.
    pub default_schema: Option<&'static str>,
    pub pre: fn(&Stmt) -> Pre,
    pub map_type: fn(&str) -> Mapped,
    /// First words of statements that are harmless to skip (the generic
    /// ones are in [`harmless`]).
    pub harmless: &'static [&'static str],
    /// A lone `INTEGER PRIMARY KEY` fills itself in (SQLite's rowid).
    pub integer_pk_is_identity: bool,
}

/// The result of mapping a dialect's type to a Logical type.
#[derive(Default)]
pub(super) struct Mapped {
    pub ty: &'static str,
    pub bits: Option<u32>,
    pub length: Option<u32>,
    pub precision: Option<u32>,
    pub scale: Option<u32>,
    pub timezone: Option<bool>,
    pub native: Option<String>,
    pub identity: bool,
    pub unknown: bool,
}

impl Mapped {
    pub fn of(ty: &'static str) -> Self {
        Mapped {
            ty,
            ..Mapped::default()
        }
    }

    pub(super) fn apply(&self, c: &mut SourceColumn) {
        c.ty = self.ty.to_string();
        c.bits = self.bits;
        c.length = self.length;
        c.precision = self.precision;
        c.scale = self.scale;
        c.timezone = self.timezone;
        c.native = self.native.clone();
    }
}

/// Split a type's text into its base and numeric arguments:
/// `decimal(12,2) unsigned` -> (`decimal unsigned`, [12, 2]); `max` and other
/// non-numeric arguments are dropped from the list but reported by the flag.
pub(super) fn type_parts(text: &str) -> (String, Vec<u32>, bool) {
    let t = text.to_lowercase().replace(['"', '[', ']', '`'], "");
    let t = t.trim();
    match t.split_once('(') {
        Some((b, rest)) => {
            let (inside, after) = rest.split_once(')').unwrap_or((rest, ""));
            let args: Vec<u32> = inside
                .split(',')
                .filter_map(|a| a.trim().parse().ok())
                .collect();
            let non_numeric = inside.split(',').any(|a| a.trim().parse::<u32>().is_err());
            let base = format!("{}{}", b.trim(), after);
            (base.trim().to_string(), args, non_numeric)
        }
        None => (t.to_string(), Vec::new(), false),
    }
}

// ---------------------------------------------------------------------
// reading

pub(super) fn read(spec: &Spec, files: &[SqlFile]) -> ReadResult {
    let mut cx = Reader {
        spec,
        schema: None,
        pending_types: Vec::new(),
        objects: Vec::new(),
        diagnostics: Vec::new(),
        descriptions: Vec::new(),
        computed: Vec::new(),
    };
    let mut parsed: Vec<(String, u32, Option<String>, Statement)> = Vec::new();
    for f in files {
        cx.schema = spec.default_schema.map(String::from);
        for s in scan(&spec.syntax, &f.path, &f.text) {
            let decision = match routine_note(&s.text) {
                Some(what) => Pre::Unmodelled(what),
                None => (spec.pre)(&s),
            };
            let mut computed_cols: Vec<(String, String)> = Vec::new();
            let sql = match decision {
                Pre::Skip => continue,
                Pre::Use(schema) => {
                    cx.schema = Some(schema);
                    continue;
                }
                Pre::Unmodelled(what) => {
                    cx.unmodelled(&s.file, s.line, &what);
                    continue;
                }
                Pre::Describe {
                    schema,
                    table,
                    column,
                    text,
                } => {
                    cx.descriptions.push(Description {
                        file: s.file.clone(),
                        line: s.line,
                        schema: schema.or_else(|| cx.schema.clone()),
                        table,
                        column,
                        text,
                    });
                    continue;
                }
                Pre::Parse(sql) => sql,
                Pre::Rewritten {
                    sql,
                    notes,
                    lost,
                    computed,
                } => {
                    computed_cols = computed;
                    for l in lost {
                        cx.unmodelled(&s.file, s.line, &l);
                    }
                    for n in notes {
                        cx.diagnostics.push(diag(
                            Severity::Warning,
                            codes_x::SYNTAX_REWRITTEN,
                            n,
                            &s.file,
                            s.line,
                            None,
                        ));
                    }
                    sql
                }
            };
            match Parser::parse_sql(spec.dialect, &sql) {
                Ok(stmts) => {
                    for st in &stmts {
                        if let (Statement::CreateTable(ct), false) = (st, computed_cols.is_empty())
                        {
                            let name = cx.qual(&ct.name);
                            for (c, native) in std::mem::take(&mut computed_cols) {
                                cx.computed.push((name.clone(), c, native));
                            }
                        }
                    }
                    for st in stmts {
                        parsed.push((s.file.clone(), s.line, cx.schema.clone(), st));
                    }
                }
                Err(e) => cx.parse_failed(&s, &e.to_string()),
            }
        }
    }
    cx.finish(parsed)
}

struct Description {
    file: String,
    line: u32,
    schema: Option<String>,
    table: String,
    column: Option<String>,
    text: String,
}

struct Reader<'s> {
    spec: &'s Spec,
    schema: Option<String>,
    /// Columns of a type the mapping does not know: (table, column, file,
    /// line, type text).
    pending_types: Vec<(QualName, String, String, u32, String)>,
    objects: Vec<SourceObject>,
    diagnostics: Vec<Diagnostic>,
    descriptions: Vec<Description>,
    /// Placeholder columns of rewritten statements: (table, column, native).
    computed: Vec<(QualName, String, String)>,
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

impl Reader<'_> {
    fn parse_failed(&mut self, s: &Stmt, err: &str) {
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
        let msg = msg
            .rsplit_once(" at Line: ")
            .map_or(msg, |(m, _)| m)
            .to_string();
        self.diagnostics.push(diag(
            Severity::Error,
            codes::PARSE_FAILED,
            format!("cannot parse statement: {msg}"),
            &s.file,
            line,
            None,
        ));
    }

    fn unmodelled(&mut self, file: &str, line: u32, what: &str) {
        self.diagnostics.push(diag(
            Severity::Warning,
            codes_x::UNMODELLED,
            format!("{what}: not imported (the model cannot express it)"),
            file,
            line,
            None,
        ));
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

    fn finish(mut self, parsed: Vec<(String, u32, Option<String>, Statement)>) -> ReadResult {
        // Definitions first, so ALTER, CREATE INDEX and comments may come
        // in any order relative to them.
        for (file, line, schema, st) in &parsed {
            self.schema = schema.clone();
            self.define(file, *line, st);
        }
        for (file, line, schema, st) in &parsed {
            self.schema = schema.clone();
            self.amend(file, *line, st);
        }
        for (table, col, native) in std::mem::take(&mut self.computed) {
            if let Some(c) = self.table_mut(&table).and_then(|t| t.columns.get_mut(&col)) {
                *c = SourceColumn {
                    native: Some(native),
                    nullable: c.nullable,
                    comment: c.comment.clone(),
                    ..SourceColumn::new("string")
                };
            }
        }
        for d in std::mem::take(&mut self.descriptions) {
            self.describe(d);
        }
        self.settle_types();
        self.canonical_references();
        for (file, line, _, st) in &parsed {
            if let Some(what) = unmodelled_kind(st, self.spec.harmless) {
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
        // `server.db.schema.table` keeps its last two parts.
        match parts.as_slice() {
            [n] => QualName {
                schema: self.schema.clone(),
                name: n.clone(),
            },
            [.., s, n] => QualName::new(Some(s), n),
            [] => QualName {
                schema: self.schema.clone(),
                name: String::new(),
            },
        }
    }

    /// Index of the Object called `name`; a name that differs only in case
    /// matches when nothing matches exactly (these dialects fold case in
    /// lookups).
    fn find(&self, name: &QualName) -> Option<usize> {
        self.objects
            .iter()
            .position(|o| &o.name == name)
            .or_else(|| {
                self.objects.iter().position(|o| {
                    o.name.name.eq_ignore_ascii_case(&name.name)
                        && match (&o.name.schema, &name.schema) {
                            (Some(a), Some(b)) => a.eq_ignore_ascii_case(b),
                            (None, None) => true,
                            _ => false,
                        }
                })
            })
    }

    fn table_mut(&mut self, name: &QualName) -> Option<&mut SourceTable> {
        let i = self.find(name)?;
        match &mut self.objects[i].body {
            ObjectBody::Table(t) => Some(t),
            _ => None,
        }
    }

    /// Foreign keys and view dependencies name tables as the file wrote
    /// them; point them at the spelling of the definition.
    fn canonical_references(&mut self) {
        let names: Vec<QualName> = self.objects.iter().map(|o| o.name.clone()).collect();
        let fix = |this: &Reader<'_>, q: &QualName| -> QualName {
            this.find(q).map_or_else(|| q.clone(), |i| names[i].clone())
        };
        let mut fixed: Vec<(usize, Vec<QualName>, Vec<QualName>)> = Vec::new();
        for (i, o) in self.objects.iter().enumerate() {
            match &o.body {
                ObjectBody::Table(t) => fixed.push((
                    i,
                    t.foreign_keys
                        .iter()
                        .map(|f| fix(self, &f.references))
                        .collect(),
                    Vec::new(),
                )),
                ObjectBody::View(v) => fixed.push((
                    i,
                    Vec::new(),
                    v.depends_on.iter().map(|d| fix(self, d)).collect(),
                )),
                _ => {}
            }
        }
        for (i, fks, deps) in fixed {
            match &mut self.objects[i].body {
                ObjectBody::Table(t) => {
                    for (f, r) in t.foreign_keys.iter_mut().zip(fks) {
                        f.references = r;
                    }
                }
                ObjectBody::View(v) => v.depends_on = deps,
                _ => {}
            }
        }
    }

    fn define(&mut self, file: &str, line: u32, st: &Statement) {
        match st {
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
            }
            Statement::CreateView(cv) => {
                let mut depends_on: Vec<QualName> = Vec::new();
                let schema = self.schema.clone();
                let _ = sqlparser::ast::visit_relations(&*cv.query, |n| {
                    let parts: Vec<String> =
                        n.0.iter().filter_map(|p| p.as_ident()).map(ident).collect();
                    let q = match parts.as_slice() {
                        [x] => QualName {
                            schema: schema.clone(),
                            name: x.clone(),
                        },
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
            }
            Statement::CreateTable(ct) => self.create_table(file, line, ct),
            _ => {}
        }
    }

    fn create_table(&mut self, file: &str, line: u32, ct: &sqlparser::ast::CreateTable) {
        let name = self.qual(&ct.name);
        if ct.query.is_some() || ct.like.is_some() {
            self.unmodelled(file, line, "CREATE TABLE ... AS / LIKE");
            return;
        }
        let shown = name.display();
        let mut comment = None;
        let mut storage: Vec<String> = Vec::new();
        let opts: &[SqlOption] = match &ct.table_options {
            CreateTableOptions::Plain(o)
            | CreateTableOptions::With(o)
            | CreateTableOptions::Options(o)
            | CreateTableOptions::TableProperties(o) => o,
            CreateTableOptions::None => &[],
        };
        for o in opts {
            match o {
                SqlOption::Comment(CommentDef::WithEq(c) | CommentDef::WithoutEq(c)) => {
                    comment = Some(c.clone());
                }
                other => {
                    let text = other.to_string().replace(" = ", "=");
                    // the next AUTO_INCREMENT value is data, not design
                    if !text.to_uppercase().starts_with("AUTO_INCREMENT") {
                        storage.push(text);
                    }
                }
            }
        }
        if ct.sqlite_table_options.options.iter().any(|_| true) {
            for o in &ct.sqlite_table_options.options {
                storage.push(o.to_string());
            }
        }
        if !storage.is_empty() {
            self.diagnostics.push(diag(
                Severity::Warning,
                codes_x::UNMODELLED,
                format!(
                    "storage options of table `{shown}` ({}) are not imported (the model cannot express them)",
                    storage.join(", ")
                ),
                file,
                line,
                Some(name.name.clone()),
            ));
        }
        if ct.partition_by.is_some() || ct.partition_of.is_some() {
            self.unmodelled(file, line, &format!("partitioning of table `{shown}`"));
        }
        if ct.inherits.is_some() {
            self.unmodelled(file, line, &format!("inheritance of table `{shown}`"));
        }
        let mut table = SourceTable::default();
        for c in &ct.columns {
            self.column(&mut table, &name, c, file, line);
        }
        for c in &ct.constraints {
            self.table_constraint(&mut table, c, None, file, line, &name);
        }
        // SQLite: INTEGER PRIMARY KEY is the rowid and fills itself in.
        if self.spec.integer_pk_is_identity
            && !storage
                .iter()
                .any(|o| o.eq_ignore_ascii_case("WITHOUT ROWID"))
            && table.primary_key.len() == 1
        {
            if let Some(c) = table.columns.get_mut(&table.primary_key[0]) {
                if c.ty == "integer" && c.bits == Some(64) && c.native.is_none() {
                    c.identity = true;
                }
            }
        }
        self.objects.push(SourceObject {
            name,
            comment,
            body: ObjectBody::Table(table),
        });
    }

    fn settle_types(&mut self) {
        for (table, col, file, line, ty_text) in std::mem::take(&mut self.pending_types) {
            if let Some(c) = self.table_mut(&table).and_then(|t| t.columns.get_mut(&col)) {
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
                        self.table_constraint(&mut table, constraint, None, file, line, &name);
                        *self.table_mut(&name).expect("just found") = table;
                    }
                }
            }
            Statement::CreateIndex(ci) => self.create_index(file, line, ci),
            _ => {}
        }
    }

    fn create_index(&mut self, file: &str, line: u32, ci: &sqlparser::ast::CreateIndex) {
        let name = self.qual(&ci.table_name);
        let label = ci
            .name
            .as_ref()
            .and_then(|n| n.0.last()?.as_ident())
            .map_or_else(String::new, |n| format!(" `{}`", n.value));
        let columns: Option<Vec<String>> = ci
            .columns
            .iter()
            .map(|c| index_column(&c.column.expr))
            .collect();
        let (Some(columns), None) = (columns, &ci.predicate) else {
            self.unmodelled(file, line, &format!("expression or filtered index{label}"));
            return;
        };
        if let Some(t) = &ci.using {
            let t = t.to_string();
            if !t.eq_ignore_ascii_case("btree") {
                self.unmodelled(file, line, &format!("the {t} index type of index{label}"));
            }
        }
        if !ci.include.is_empty() {
            self.unmodelled(file, line, &format!("the INCLUDE columns of index{label}"));
        }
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

    fn describe(&mut self, d: Description) {
        let q = QualName {
            schema: d.schema,
            name: d.table,
        };
        let Some(i) = self.find(&q) else {
            self.unknown_ref(&d.file, d.line, &format!("`{}`", q.display()));
            return;
        };
        match d.column {
            None => self.objects[i].comment = Some(d.text),
            Some(col) => {
                let found = match &mut self.objects[i].body {
                    ObjectBody::Table(t) => {
                        t.columns.get_mut(&col).map(|c| c.comment = Some(d.text))
                    }
                    _ => None,
                };
                if found.is_none() {
                    self.unknown_ref(&d.file, d.line, &format!("column `{}.{col}`", q.display()));
                }
            }
        }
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
        let mut mapped = (self.spec.map_type)(&ty_text);
        mapped.apply(&mut col);
        // `enum('a','b')` columns become an Enum Object of their own.
        if let sqlparser::ast::DataType::Enum(values, _) = &c.data_type {
            let values: Vec<String> = values
                .iter()
                .map(|v| match v {
                    sqlparser::ast::EnumMember::Name(n) => n.clone(),
                    sqlparser::ast::EnumMember::NamedValue(n, _) => n.clone(),
                })
                .collect();
            let ename = QualName {
                schema: tname.schema.clone(),
                name: format!("{}_{}", tname.name, cname),
            };
            self.objects.push(SourceObject {
                name: ename.clone(),
                comment: None,
                body: ObjectBody::Enum { values },
            });
            col.ty = "enum".into();
            col.native = None;
            col.user_type = Some(ename);
            mapped.unknown = false;
        }
        if mapped.unknown {
            self.pending_types.push((
                tname.clone(),
                cname.clone(),
                file.to_string(),
                line,
                ty_text.clone(),
            ));
        }
        let mut extra = String::new();
        let mut computed = false;
        for o in &c.options {
            match &o.option {
                ColumnOption::NotNull => col.nullable = false,
                ColumnOption::Null => col.nullable = true,
                ColumnOption::PrimaryKey(_) => {
                    col.nullable = false;
                    table.primary_key = vec![cname.clone()];
                }
                ColumnOption::Default(Expr::Value(v)) if matches!(v.value, Value::Null) => {}
                ColumnOption::Default(e) => {
                    col.default = Some(
                        self.sequence_default(e)
                            .unwrap_or_else(|| column_default(e)),
                    )
                }
                ColumnOption::Comment(t) => col.comment = Some(t.clone()),
                ColumnOption::Collation(n) => extra.push_str(&format!(" COLLATE {n}")),
                ColumnOption::OnUpdate(e) => extra.push_str(&format!(" ON UPDATE {e}")),
                ColumnOption::Identity(_) => mapped.identity = true,
                ColumnOption::DialectSpecific(tokens) => {
                    let t: String = tokens.iter().map(|t| t.to_string()).collect();
                    if t.eq_ignore_ascii_case("AUTO_INCREMENT")
                        || t.eq_ignore_ascii_case("AUTOINCREMENT")
                    {
                        mapped.identity = true;
                    }
                }
                ColumnOption::Generated {
                    generation_expr: None,
                    ..
                } => mapped.identity = true,
                ColumnOption::Generated {
                    generation_expr: Some(e),
                    generated_as,
                    generation_expr_mode,
                    ..
                } => {
                    computed = true;
                    let _ = generated_as;
                    let mode = match generation_expr_mode {
                        Some(sqlparser::ast::GeneratedExpressionMode::Stored) => " STORED",
                        Some(sqlparser::ast::GeneratedExpressionMode::Virtual) => " VIRTUAL",
                        None => "",
                    };
                    extra.push_str(&format!(" GENERATED ALWAYS AS ({e}){mode}"));
                }
                ColumnOption::Unique(u) => {
                    let mut u = u.clone();
                    u.name = u.name.or_else(|| o.name.clone());
                    let k = TableConstraint::Unique(u);
                    self.table_constraint(table, &k, Some(&cname), file, line, tname);
                }
                ColumnOption::ForeignKey(f) => {
                    let mut f = f.clone();
                    f.name = f.name.or_else(|| o.name.clone());
                    let k = TableConstraint::ForeignKey(f);
                    self.table_constraint(table, &k, Some(&cname), file, line, tname);
                }
                ColumnOption::Check(k) => {
                    let mut k = k.clone();
                    k.name = k.name.or_else(|| o.name.clone());
                    let k = TableConstraint::Check(k);
                    self.table_constraint(table, &k, Some(&cname), file, line, tname);
                }
                _ => {}
            }
        }
        col.default = col.default.take().map(|d| fit_default(&col.ty, d));
        if !extra.is_empty() {
            let base = col.native.clone().unwrap_or_else(|| ty_text.to_lowercase());
            col.native = Some(format!("{base}{extra}"));
        }
        if computed {
            self.unmodelled(
                file,
                line,
                &format!(
                    "the generated expression of column `{}.{cname}`",
                    tname.name
                ),
            );
        }
        if mapped.identity {
            col.identity = true;
            col.nullable = false;
        }
        table.columns.insert(cname, col);
    }

    /// `nextval(seq)` and `NEXT VALUE FOR seq` defaults.
    fn sequence_default(&self, e: &Expr) -> Option<SourceDefault> {
        let mut cur = e;
        while let Expr::Nested(inner) = cur {
            cur = inner;
        }
        let text = cur.to_string();
        let lower = text.to_lowercase();
        let name = if lower.starts_with("nextval(") {
            text["nextval(".len()..].trim_end_matches(')').to_string()
        } else if lower.starts_with("next value for ") {
            text["next value for ".len()..].to_string()
        } else {
            return None;
        };
        let name = name.trim().trim_matches('\'');
        let parts: Vec<&str> = name
            .split('.')
            .map(|p| p.trim().trim_matches(['`', '[', ']', '"']))
            .collect();
        Some(SourceDefault::Sequence {
            name: match parts.as_slice() {
                [n] => QualName {
                    schema: self.schema.clone(),
                    name: (*n).to_string(),
                },
                [.., s, n] => QualName::new(Some(s), n),
                [] => return None,
            },
        })
    }

    /// Add a constraint to `table`. `column` is the column an inline
    /// constraint was written on (it names the columns when none are listed).
    fn table_constraint(
        &mut self,
        table: &mut SourceTable,
        c: &TableConstraint,
        column: Option<&str>,
        file: &str,
        line: u32,
        tname: &QualName,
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
                name: u.name.as_ref().or(u.index_name.as_ref()).map(ident),
                columns: cols(&u.columns),
            }),
            TableConstraint::Check(k) => table.checks.push(SourceCheck {
                name: k.name.as_ref().map(ident),
                expression: k.expr.to_string(),
            }),
            TableConstraint::Index(ix) => {
                let label = ix
                    .name
                    .as_ref()
                    .map_or_else(String::new, |n| format!(" `{}`", n.value));
                let columns: Option<Vec<String>> = ix
                    .columns
                    .iter()
                    .map(|c| index_column(&c.column.expr))
                    .collect();
                let Some(columns) = columns else {
                    self.unmodelled(
                        file,
                        line,
                        &format!("expression or prefix index{label} of `{}`", tname.name),
                    );
                    return;
                };
                for o in &ix.index_options {
                    let text = o.to_string();
                    if text.to_uppercase().starts_with("USING")
                        && !text.to_uppercase().contains("BTREE")
                    {
                        self.unmodelled(
                            file,
                            line,
                            &format!(
                                "the {} index type of index{label} of `{}`",
                                text.to_uppercase().trim_start_matches("USING ").trim(),
                                tname.name
                            ),
                        );
                    }
                }
                table.indexes.push(SourceIndex {
                    name: ix.name.as_ref().map(ident),
                    columns,
                    unique: false,
                });
            }
            TableConstraint::FulltextOrSpatial(f) => {
                let kind = if f.fulltext { "FULLTEXT" } else { "SPATIAL" };
                let label = f
                    .opt_index_name
                    .as_ref()
                    .map_or_else(String::new, |n| format!(" `{}`", n.value));
                self.unmodelled(
                    file,
                    line,
                    &format!("{kind} index{label} of `{}`", tname.name),
                );
            }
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

/// These dialects write booleans as 0/1 and often quote numbers
/// (`DEFAULT '1'`); give the default the shape of the column's type.
pub(super) fn fit_default(ty: &str, d: SourceDefault) -> SourceDefault {
    let as_number = |d: &SourceDefault| match d {
        SourceDefault::Int { value } => Some(value.to_string()),
        SourceDefault::Str { value } => Some(value.trim().to_string()),
        SourceDefault::Float { value } => Some(value.to_string()),
        _ => None,
    };
    match ty {
        "boolean" => match as_number(&d).as_deref() {
            Some("1") => SourceDefault::Bool { value: true },
            Some("0") => SourceDefault::Bool { value: false },
            _ => d,
        },
        "integer" | "decimal" | "float" => match &d {
            SourceDefault::Str { value } => match number(value.trim()) {
                n @ (SourceDefault::Int { .. } | SourceDefault::Float { .. }) => n,
                _ => d,
            },
            _ => d,
        },
        _ => d,
    }
}

pub(super) fn column_default(e: &Expr) -> SourceDefault {
    let strip = |e: &Expr| -> Expr {
        // T-SQL writes defaults as `((0))` and `('x')`
        let mut cur = e.clone();
        while let Expr::Nested(inner) = cur {
            cur = *inner;
        }
        cur
    };
    let e = &strip(e);
    match e {
        Expr::Value(v) => value_default(&v.value).unwrap_or_else(|| expression(e)),
        Expr::UnaryOp {
            op: UnaryOperator::Minus,
            expr,
        } => match strip(expr) {
            Expr::Value(v) => match &v.value {
                Value::Number(n, _) => number(&format!("-{n}")),
                _ => expression(e),
            },
            _ => expression(e),
        },
        _ => expression(e),
    }
}

/// What a statement is called in the report when the importer does not
/// handle it; `None` for handled statements and harmless ones.
fn unmodelled_kind(st: &Statement, extra_harmless: &[&str]) -> Option<String> {
    use AlterTableOperation as Op;
    match st {
        Statement::CreateView(_) | Statement::CreateIndex(_) | Statement::CreateSequence { .. } => {
            return None
        }
        Statement::CreateTable(ct) if ct.query.is_none() && ct.like.is_none() => return None,
        Statement::AlterTable(at)
            if at
                .operations
                .iter()
                .all(|o| matches!(o, Op::AddConstraint { .. })) =>
        {
            return None
        }
        _ => {}
    }
    let text = st.to_string();
    let upper = text.to_uppercase();
    let first = upper.split_whitespace().next().unwrap_or_default();
    if harmless(first) || extra_harmless.contains(&first) {
        return None;
    }
    if matches!(first, "GRANT" | "REVOKE" | "DENY") {
        return Some(format!("permissions ({first})"));
    }
    let words: Vec<&str> = upper
        .split_whitespace()
        .filter(|w| !matches!(*w, "IF" | "NOT" | "EXISTS" | "OR" | "REPLACE"))
        .take_while(|w| w.chars().all(|c| c.is_ascii_alphabetic()))
        .take(2)
        .collect();
    Some(words.join(" "))
}

/// Statements that never describe design: session settings, transactions,
/// data, clean-up.
fn harmless(first: &str) -> bool {
    matches!(
        first,
        "SET"
            | "USE"
            | "SELECT"
            | "BEGIN"
            | "COMMIT"
            | "ROLLBACK"
            | "START"
            | "INSERT"
            | "UPDATE"
            | "DELETE"
            | "DROP"
            | "LOCK"
            | "UNLOCK"
            | "ANALYZE"
            | "VACUUM"
            | "PRAGMA"
            | "TRUNCATE"
    )
}

/// `CREATE [OR ...] TRIGGER|PROCEDURE|FUNCTION|EVENT name ...`: what it is,
/// when it is one of the routine kinds the model does not hold.
fn routine_note(text: &str) -> Option<String> {
    let body = strip_leading_comments(text);
    let mut words = body
        .split(|c: char| c.is_whitespace() || c == '(' || c == ';')
        .filter(|w| !w.is_empty());
    if !words.next()?.eq_ignore_ascii_case("CREATE") && !body.to_uppercase().starts_with("ALTER ") {
        return None;
    }
    let mut kind = None;
    let mut name = None;
    for w in words {
        let u = w.to_uppercase();
        if kind.is_none() {
            match u.as_str() {
                "TRIGGER" => kind = Some("trigger"),
                "PROCEDURE" | "PROC" => kind = Some("stored procedure"),
                "FUNCTION" => kind = Some("function"),
                "EVENT" => kind = Some("event"),
                "TABLE" | "VIEW" | "INDEX" | "SEQUENCE" | "UNIQUE" | "SCHEMA" | "TYPE"
                | "VIRTUAL" | "FULLTEXT" | "SPATIAL" | "CLUSTERED" | "NONCLUSTERED" => return None,
                _ => {}
            }
        } else if !matches!(u.as_str(), "IF" | "NOT" | "EXISTS") {
            name = Some(w);
            break;
        }
    }
    let kind = kind?;
    let name = name.map_or(String::new(), |n| {
        format!(" `{}`", n.replace(['`', '[', ']', '"'], ""))
    });
    Some(format!("{kind}{name}"))
}

pub(super) fn strip_leading_comments(text: &str) -> &str {
    let mut t = text.trim_start();
    loop {
        if let Some(rest) = t.strip_prefix("--") {
            t = rest.split_once('\n').map_or("", |(_, r)| r).trim_start();
        } else if let Some(rest) = t.strip_prefix('#') {
            t = rest.split_once('\n').map_or("", |(_, r)| r).trim_start();
        } else if let Some(rest) = t.strip_prefix("/*") {
            t = rest.split_once("*/").map_or("", |(_, r)| r).trim_start();
        } else {
            return t;
        }
    }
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

/// These dialects keep an identifier's case as written.
fn ident(i: &Ident) -> String {
    i.value.clone()
}

fn index_column(e: &Expr) -> Option<String> {
    match e {
        Expr::Identifier(i) => Some(ident(i)),
        Expr::CompoundIdentifier(parts) => parts.last().map(ident),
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
        Value::SingleQuotedString(s) | Value::NationalStringLiteral(s) => {
            Some(SourceDefault::Str { value: s.clone() })
        }
        _ => None,
    }
}

// ---------------------------------------------------------------------
// the statement scanner

/// Split SQL text into statements at top-level terminators, ignoring those
/// inside strings, quoted identifiers and comments. Comment-only and empty
/// statements are dropped. Each statement records the line of its first
/// token.
pub(super) fn scan(syn: &Syntax, file: &str, text: &str) -> Vec<Stmt> {
    let chars: Vec<char> = text.chars().collect();
    let mut sc = Scan {
        out: Vec::new(),
        cur: String::new(),
        cur_line: None,
        base: 1,
        line: 1,
        significant: false,
        delimiter: ";".to_string(),
    };
    let mut i = 0;
    let mut at_line_start = true;
    while i < chars.len() {
        let c = chars[i];
        let next = chars.get(i + 1).copied();
        // client commands that sit on a line of their own
        if at_line_start && (syn.delimiter_command || syn.go_batches) {
            let end = chars[i..]
                .iter()
                .position(|&d| d == '\n')
                .map_or(chars.len(), |p| i + p);
            let line_text: String = chars[i..end].iter().collect();
            let trimmed = line_text.trim();
            let upper = trimmed.to_uppercase();
            if syn.delimiter_command && upper.starts_with("DELIMITER ") && sc.cur.trim().is_empty()
            {
                sc.delimiter = trimmed[10..].trim().to_string();
                i = end;
                at_line_start = false;
                continue;
            }
            if syn.go_batches
                && (upper == "GO"
                    || upper.starts_with("GO ") && upper[3..].trim().parse::<u32>().is_ok())
            {
                sc.flush(file);
                i = end;
                at_line_start = false;
                continue;
            }
        }
        if c == '\n' {
            at_line_start = true;
        } else if !c.is_whitespace() {
            at_line_start = false;
        }
        // comments
        let line_comment = (c == '-' && next == Some('-')) || (syn.hash_comment && c == '#');
        if line_comment {
            while i < chars.len() && chars[i] != '\n' {
                sc.cur.push(chars[i]);
                i += 1;
            }
            continue;
        }
        if c == '/' && next == Some('*') {
            let mut depth = 0;
            while i < chars.len() {
                if chars[i] == '/' && chars.get(i + 1) == Some(&'*') {
                    depth += 1;
                    sc.cur.push_str("/*");
                    i += 2;
                } else if chars[i] == '*' && chars.get(i + 1) == Some(&'/') {
                    depth -= 1;
                    sc.cur.push_str("*/");
                    i += 2;
                    if depth == 0 || (!syn.nested_comments && depth <= 1) {
                        break;
                    }
                } else {
                    sc.bump(chars[i]);
                    sc.cur.push(chars[i]);
                    i += 1;
                }
            }
            continue;
        }
        if !c.is_whitespace() && sc.cur_line.is_none() {
            sc.cur_line = Some(sc.line);
        }
        // quoted text
        let closer = match c {
            '\'' | '"' => Some(c),
            '`' if syn.backticks => Some('`'),
            '[' if syn.brackets => Some(']'),
            _ => None,
        };
        if let Some(close) = closer {
            let escapes = syn.backslash_escapes && (c == '\'' || c == '"');
            sc.cur.push(c);
            i += 1;
            while i < chars.len() {
                let d = chars[i];
                sc.bump(d);
                sc.cur.push(d);
                i += 1;
                if escapes && d == '\\' && i < chars.len() {
                    sc.bump(chars[i]);
                    sc.cur.push(chars[i]);
                    i += 1;
                } else if d == close {
                    if chars.get(i) == Some(&close) {
                        sc.cur.push(close);
                        i += 1;
                    } else {
                        break;
                    }
                }
            }
            sc.significant = true;
            continue;
        }
        // terminator
        let delim: Vec<char> = sc.delimiter.chars().collect();
        if chars[i..].starts_with(&delim) && !delim.is_empty() && sc.ends_here(syn, &delim) {
            i += delim.len();
            sc.flush(file);
            continue;
        }
        if !c.is_whitespace() {
            sc.significant = true;
        }
        sc.bump(c);
        sc.cur.push(c);
        i += 1;
    }
    sc.flush(file);
    sc.out
}

struct Scan {
    out: Vec<Stmt>,
    cur: String,
    cur_line: Option<u32>,
    base: u32,
    line: u32,
    significant: bool,
    delimiter: String,
}

impl Scan {
    fn bump(&mut self, c: char) {
        if c == '\n' {
            self.line += 1;
        }
    }

    fn flush(&mut self, file: &str) {
        let text = std::mem::take(&mut self.cur);
        let l = self.cur_line.take();
        if self.significant {
            if let Some(l) = l {
                self.out.push(Stmt {
                    file: file.to_string(),
                    base: self.base,
                    line: l,
                    text,
                });
            }
        }
        self.significant = false;
        self.base = self.line;
    }

    /// Whether the terminator at the cursor really ends the statement: a
    /// routine body keeps its inner `;`.
    fn ends_here(&self, syn: &Syntax, delim: &[char]) -> bool {
        if delim != [';'] {
            return true;
        }
        match syn.bodies {
            Bodies::None => true,
            Bodies::UntilGo => !is_routine_header(&self.cur),
            Bodies::BeginEnd => {
                !is_trigger_header(&self.cur) || last_word(&self.cur).eq_ignore_ascii_case("END")
            }
        }
    }
}

fn is_routine_header(cur: &str) -> bool {
    let t = strip_leading_comments(cur).to_uppercase();
    let mut w = t.split_whitespace();
    let (a, b) = (w.next(), w.next());
    let rest: Vec<&str> = w.take(2).collect();
    matches!(a, Some("CREATE") | Some("ALTER"))
        && (matches!(b, Some("TRIGGER" | "PROC" | "PROCEDURE" | "FUNCTION"))
            || (b == Some("OR") && rest.first() == Some(&"ALTER")))
}

fn is_trigger_header(cur: &str) -> bool {
    let t = strip_leading_comments(cur).to_uppercase();
    let w: Vec<&str> = t.split_whitespace().take(3).collect();
    w.first() == Some(&"CREATE")
        && (w.get(1) == Some(&"TRIGGER")
            || (matches!(w.get(1), Some(&"TEMP") | Some(&"TEMPORARY"))
                && w.get(2) == Some(&"TRIGGER")))
}

fn last_word(s: &str) -> &str {
    s.trim_end()
        .rsplit(|c: char| !c.is_alphanumeric() && c != '_')
        .next()
        .unwrap_or("")
}

// ---------------------------------------------------------------------
// for live readers, which hold SQL text from a catalog rather than files

/// A column default or check expression, as the catalog prints it, read the
/// way a DDL file's would be: `column_default` plus the type fit.
pub(super) fn default_from_text(dialect: &dyn Dialect, text: &str, ty: &str) -> SourceDefault {
    match Parser::new(dialect)
        .try_with_sql(text)
        .and_then(|mut p| p.parse_expr())
    {
        Ok(e) => fit_default(ty, column_default(&e)),
        Err(_) => SourceDefault::Expression {
            text: text.to_string(),
        },
    }
}

/// A check expression re-rendered like the DDL reader renders it.
pub(super) fn check_from_text(dialect: &dyn Dialect, text: &str) -> String {
    match Parser::new(dialect)
        .try_with_sql(text)
        .and_then(|mut p| p.parse_expr())
    {
        Ok(e) => e.to_string(),
        Err(_) => text.to_string(),
    }
}

/// A view from its stored text (a `SELECT`, or a whole `CREATE VIEW`): the
/// query as the DDL reader renders it and the relations it reads, with
/// unqualified names in `schema`. `None` when the text cannot be parsed.
pub(super) fn view_from_text(
    dialect: &dyn Dialect,
    sql: &str,
    schema: Option<&str>,
) -> Option<SourceView> {
    let stmts = Parser::parse_sql(dialect, sql).ok()?;
    let query = match stmts.into_iter().next()? {
        Statement::CreateView(cv) => *cv.query,
        Statement::Query(q) => *q,
        _ => return None,
    };
    let mut depends_on: Vec<QualName> = Vec::new();
    let _ = sqlparser::ast::visit_relations(&query, |n| {
        let parts: Vec<String> = n.0.iter().filter_map(|p| p.as_ident()).map(ident).collect();
        let q = match parts.as_slice() {
            [x] => QualName {
                schema: schema.map(String::from),
                name: x.clone(),
            },
            [.., sc, x] => QualName::new(Some(sc), x),
            [] => return std::ops::ControlFlow::<()>::Continue(()),
        };
        if !depends_on.contains(&q) {
            depends_on.push(q);
        }
        std::ops::ControlFlow::<()>::Continue(())
    });
    Some(SourceView {
        definition: Some(query.to_string()),
        depends_on,
    })
}

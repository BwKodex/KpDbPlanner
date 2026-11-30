//! MSSQL (T-SQL) DDL reader, for scripts as SSMS writes them: `[bracketed]`
//! names, `GO` batches, `WITH (...)` and `ON [PRIMARY]` storage clauses,
//! `CLUSTERED` keys, `ALTER TABLE ... WITH CHECK ADD CONSTRAINT`,
//! `sp_addextendedproperty` descriptions.
//!
//! `sqlparser`'s MSSQL dialect reads plain T-SQL DDL but not those SSMS
//! decorations, so each statement goes through [`pre`] first: it removes the
//! storage and index-layout clauses (listed in the report as not imported),
//! rewrites computed columns (their definition lands in the native option),
//! and turns descriptions into comments. Triggers, procedures and functions
//! are listed in the report without being parsed.

use sqlparser::dialect::MsSqlDialect;

use super::ddl::{self, type_parts, Bodies, Mapped, Pre, Spec, Stmt, Syntax};
use super::model::{SourceColumn, SourceDefault, SourceView};
use super::{ReadResult, SqlFile};

pub const DIALECT: &str = "mssql";
const DEFAULT_SCHEMA: &str = "dbo";

pub fn read(files: &[SqlFile]) -> ReadResult {
    let spec = Spec {
        dialect: &MsSqlDialect {},
        syntax: Syntax {
            nested_comments: true,
            brackets: true,
            go_batches: true,
            bodies: Bodies::UntilGo,
            ..Syntax::default()
        },
        default_schema: Some(DEFAULT_SCHEMA),
        pre,
        map_type,
        harmless: &["PRINT", "DECLARE", "IF", "WAITFOR", "DBCC", "RECONFIGURE"],
        integer_pk_is_identity: false,
    };
    ddl::read(&spec, files)
}

// ---------------------------------------------------------------------
// tokens

#[derive(Clone, PartialEq, Debug)]
enum Kind {
    Space,
    Word,
    /// `[x]`, `"x"`
    Quoted,
    Str,
    Sym,
}

#[derive(Clone, Debug)]
struct Tok {
    kind: Kind,
    text: String,
}

impl Tok {
    fn is_word(&self, w: &str) -> bool {
        self.kind == Kind::Word && self.text.eq_ignore_ascii_case(w)
    }
    fn is_sym(&self, c: char) -> bool {
        self.kind == Kind::Sym && self.text.starts_with(c)
    }
}

fn tokenize(text: &str) -> Vec<Tok> {
    let chars: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    let push = |out: &mut Vec<Tok>, kind: Kind, s: String| out.push(Tok { kind, text: s });
    while i < chars.len() {
        let c = chars[i];
        let start = i;
        if c.is_whitespace() {
            while i < chars.len() && chars[i].is_whitespace() {
                i += 1;
            }
            push(&mut out, Kind::Space, chars[start..i].iter().collect());
        } else if c == '-' && chars.get(i + 1) == Some(&'-') {
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
            push(&mut out, Kind::Space, chars[start..i].iter().collect());
        } else if c == '/' && chars.get(i + 1) == Some(&'*') {
            let mut depth = 0;
            while i < chars.len() {
                if chars[i] == '/' && chars.get(i + 1) == Some(&'*') {
                    depth += 1;
                    i += 2;
                } else if chars[i] == '*' && chars.get(i + 1) == Some(&'/') {
                    depth -= 1;
                    i += 2;
                    if depth == 0 {
                        break;
                    }
                } else {
                    i += 1;
                }
            }
            push(&mut out, Kind::Space, chars[start..i].iter().collect());
        } else if c == '\'' || c == '"' || c == '[' {
            let close = if c == '[' { ']' } else { c };
            i += 1;
            while i < chars.len() {
                if chars[i] == close {
                    if chars.get(i + 1) == Some(&close) {
                        i += 2;
                        continue;
                    }
                    i += 1;
                    break;
                }
                i += 1;
            }
            let kind = if c == '\'' { Kind::Str } else { Kind::Quoted };
            push(&mut out, kind, chars[start..i].iter().collect());
        } else if c.is_alphanumeric() || c == '_' || c == '@' || c == '#' || c == '$' {
            while i < chars.len()
                && (chars[i].is_alphanumeric() || matches!(chars[i], '_' | '@' | '#' | '$'))
            {
                i += 1;
            }
            push(&mut out, Kind::Word, chars[start..i].iter().collect());
        } else if (c == 'N' || c == 'n') && chars.get(i + 1) == Some(&'\'') {
            unreachable!("handled by the word rule");
        } else {
            i += 1;
            push(&mut out, Kind::Sym, c.to_string());
        }
    }
    out
}

fn render(toks: &[Tok]) -> String {
    toks.iter().map(|t| t.text.as_str()).collect()
}

/// Index of the next non-space token at or after `i`.
fn skip_space(toks: &[Tok], mut i: usize) -> usize {
    while i < toks.len() && toks[i].kind == Kind::Space {
        i += 1;
    }
    i
}

/// Index just past the bracket group that opens at `open`.
fn close_of(toks: &[Tok], open: usize) -> usize {
    let mut depth = 0;
    let mut i = open;
    while i < toks.len() {
        if toks[i].is_sym('(') {
            depth += 1;
        } else if toks[i].is_sym(')') {
            depth -= 1;
            if depth == 0 {
                return i + 1;
            }
        }
        i += 1;
    }
    toks.len()
}

/// The dotted name after the first word `keyword`, as written.
fn name_after(toks: &[Tok], keyword: &str) -> Option<String> {
    let k = toks.iter().position(|t| t.is_word(keyword))?;
    let mut i = skip_space(toks, k + 1);
    let mut name = String::new();
    while i < toks.len() && matches!(toks[i].kind, Kind::Word | Kind::Quoted) {
        name.push_str(&toks[i].text);
        if i + 1 < toks.len() && toks[i + 1].is_sym('.') {
            name.push('.');
            i += 2;
        } else {
            break;
        }
    }
    (!name.is_empty()).then_some(name)
}

/// What [`strip_storage`] took out.
struct Stripped {
    toks: Vec<Tok>,
    removed: Vec<String>,
}

/// Remove the clauses `sqlparser` cannot read and the model cannot hold:
/// `WITH (...)` option lists, `ON [filegroup]`, `TEXTIMAGE_ON`, `CLUSTERED`
/// and `NONCLUSTERED`, replication and sparse markers.
fn strip_storage(toks: &[Tok]) -> Stripped {
    let mut out: Vec<Tok> = Vec::new();
    let mut removed: Vec<String> = Vec::new();
    let mut i = 0;
    while i < toks.len() {
        let t = &toks[i];
        let mut cut = None;
        if t.is_word("WITH") {
            let j = skip_space(toks, i + 1);
            if j < toks.len() && toks[j].is_sym('(') {
                cut = Some((close_of(toks, j), None));
            }
        } else if t.is_word("ON") {
            // `ON [PRIMARY]`, `ON ps(col)`; not `ON DELETE`/`ON UPDATE`, nor
            // the `ON table` of CREATE INDEX (preceded by the index name).
            let j = skip_space(toks, i + 1);
            let prev = out.iter().rev().find(|t| t.kind != Kind::Space);
            let after_constraint_end = prev.is_some_and(|p| {
                p.is_sym(')')
                    || p.is_word("ASC")
                    || p.is_word("DESC")
                    || p.is_word("NONCLUSTERED")
                    || p.is_word("CLUSTERED")
            });
            let is_action = toks
                .get(j)
                .is_some_and(|n| n.is_word("DELETE") || n.is_word("UPDATE"));
            let is_filegroup = toks
                .get(j)
                .is_some_and(|n| matches!(n.kind, Kind::Quoted | Kind::Word))
                && !is_action
                && after_constraint_end
                && !statement_is_create_index_header(&out);
            if is_filegroup {
                let mut k = j + 1;
                if toks.get(k).is_some_and(|n| n.is_sym('(')) {
                    k = close_of(toks, k);
                }
                cut = Some((k, None));
            }
        } else if t.is_word("TEXTIMAGE_ON") || t.is_word("FILESTREAM_ON") {
            let j = skip_space(toks, i + 1);
            cut = Some((j + 1, None));
        } else if t.is_word("CLUSTERED")
            || t.is_word("NONCLUSTERED")
            || t.is_word("ROWGUIDCOL")
            || t.is_word("SPARSE")
        {
            cut = Some((i + 1, Some(t.text.to_uppercase())));
        } else if t.is_word("NOT") {
            // NOT FOR REPLICATION
            let a = skip_space(toks, i + 1);
            let b = skip_space(toks, a + 1);
            if toks.get(a).is_some_and(|x| x.is_word("FOR"))
                && toks.get(b).is_some_and(|x| x.is_word("REPLICATION"))
            {
                cut = Some((b + 1, None));
            }
        }
        match cut {
            Some((end, label)) => {
                let text = render(&toks[i..end]).trim().to_string();
                let upper = text.to_uppercase();
                match label.as_deref() {
                    // physical layout every SSMS script repeats; not worth a line
                    Some("CLUSTERED" | "NONCLUSTERED") => {}
                    Some(l) => removed.push(l.to_string()),
                    None => {
                        if !upper.contains("FOR REPLICATION")
                            && !is_default_filegroup(&upper)
                            && !is_default_with(&text)
                        {
                            removed.push(text.split_whitespace().collect::<Vec<_>>().join(" "));
                        }
                    }
                }
                // keep one space so neighbours do not fuse
                out.push(Tok {
                    kind: Kind::Space,
                    text: " ".into(),
                });
                i = end;
            }
            None => {
                out.push(t.clone());
                i += 1;
            }
        }
    }
    removed.dedup();
    Stripped { toks: out, removed }
}

/// `ON [PRIMARY]` and `TEXTIMAGE_ON [PRIMARY]`: the default filegroup.
fn is_default_filegroup(upper: &str) -> bool {
    let t: String = upper.split_whitespace().collect::<Vec<_>>().join(" ");
    matches!(
        t.as_str(),
        "ON [PRIMARY]"
            | "ON PRIMARY"
            | "ON [DEFAULT]"
            | "ON \"DEFAULT\""
            | "TEXTIMAGE_ON [PRIMARY]"
            | "TEXTIMAGE_ON PRIMARY"
    )
}

/// `WITH (...)` lists that only restate SQL Server's defaults (what SSMS
/// writes on every key and index).
fn is_default_with(text: &str) -> bool {
    let inner = text
        .trim()
        .trim_start_matches(|c: char| c.is_alphabetic())
        .trim()
        .trim_start_matches('(')
        .trim_end_matches(')');
    inner.split(',').all(|opt| {
        let o: String = opt
            .split_whitespace()
            .collect::<Vec<_>>()
            .join("")
            .to_uppercase();
        matches!(
            o.as_str(),
            "PAD_INDEX=OFF"
                | "STATISTICS_NORECOMPUTE=OFF"
                | "IGNORE_DUP_KEY=OFF"
                | "ALLOW_ROW_LOCKS=ON"
                | "ALLOW_PAGE_LOCKS=ON"
                | "OPTIMIZE_FOR_SEQUENTIAL_KEY=OFF"
                | "SORT_IN_TEMPDB=OFF"
                | "DROP_EXISTING=OFF"
                | "ONLINE=OFF"
                | "FILLFACTOR=0"
                | "FILLFACTOR=100"
                | "DATA_COMPRESSION=NONE"
                | "STATISTICS_INCREMENTAL=OFF"
        )
    })
}

/// `NEXT VALUE FOR seq` becomes `nextval(seq)`, which `sqlparser` reads.
fn rewrite_next_value_for(toks: &[Tok]) -> (Vec<Tok>, usize) {
    let mut out = Vec::new();
    let mut n = 0;
    let mut i = 0;
    while i < toks.len() {
        let a = skip_space(toks, i + 1);
        let b = skip_space(toks, a + 1);
        if toks[i].is_word("NEXT")
            && toks.get(a).is_some_and(|t| t.is_word("VALUE"))
            && toks.get(b).is_some_and(|t| t.is_word("FOR"))
        {
            let mut k = skip_space(toks, b + 1);
            let mut name = String::new();
            while k < toks.len() && matches!(toks[k].kind, Kind::Word | Kind::Quoted) {
                name.push_str(&toks[k].text);
                if toks.get(k + 1).is_some_and(|t| t.is_sym('.')) {
                    name.push('.');
                    k += 2;
                } else {
                    k += 1;
                    break;
                }
            }
            out.push(Tok {
                kind: Kind::Word,
                text: format!("nextval({name})"),
            });
            n += 1;
            i = k;
            continue;
        }
        out.push(toks[i].clone());
        i += 1;
    }
    (out, n)
}

/// Whether the tokens so far are `CREATE [UNIQUE] [..] INDEX name`, i.e.
/// the next `ON` introduces the table.
fn statement_is_create_index_header(done: &[Tok]) -> bool {
    let words: Vec<&Tok> = done.iter().filter(|t| t.kind == Kind::Word).collect();
    words.iter().any(|t| t.is_word("INDEX")) && !words.iter().any(|t| t.is_word("ON"))
}

// ---------------------------------------------------------------------
// pre

fn pre(s: &Stmt) -> Pre {
    let body = ddl::strip_leading_comments(&s.text);
    let toks = tokenize(body);
    let words: Vec<String> = toks
        .iter()
        .filter(|t| t.kind == Kind::Word)
        .take(4)
        .map(|t| t.text.to_uppercase())
        .collect();
    let w = |n: usize| words.get(n).map_or("", String::as_str);
    match (w(0), w(1)) {
        ("SET", _) | ("USE", _) | ("GO", _) => return Pre::Skip,
        ("CREATE", "SCHEMA") => return Pre::Skip,
        ("DENY", _) => return Pre::Unmodelled("permissions (DENY)".into()),
        ("CREATE", "LOGIN" | "USER" | "ROLE") | ("ALTER", "ROLE" | "AUTHORIZATION") => {
            return Pre::Unmodelled(format!("permissions ({} {})", w(0), w(1)))
        }
        ("CREATE" | "ALTER", "DATABASE") => return Pre::Skip,
        ("EXEC" | "EXECUTE", _) => return exec(&toks),
        ("ALTER", "TABLE") => {
            // `ALTER TABLE t CHECK CONSTRAINT fk` switches enforcement on
            let after_name = {
                let mut i = skip_space(&toks, 0);
                // ALTER TABLE name
                i = skip_space(&toks, i + 1);
                i = skip_space(&toks, i + 1);
                while toks.get(i).is_some() && toks.get(i + 1).is_some_and(|t| t.is_sym('.')) {
                    i = skip_space(&toks, i + 2);
                    i += 1;
                }
                skip_space(&toks, i)
            };
            let w1 = toks.get(after_name);
            let w2 = toks.get(skip_space(&toks, after_name + 1));
            let kw = |t: Option<&Tok>, k: &str| t.is_some_and(|t| t.is_word(k));
            if (kw(w1, "CHECK") || kw(w1, "NOCHECK")) && kw(w2, "CONSTRAINT") {
                return Pre::Skip;
            }
        }
        ("CREATE", _) => {
            let upper = words.join(" ");
            if upper.contains("COLUMNSTORE") || upper.contains("XML") || upper.contains("SPATIAL") {
                let name = name_after(&toks, "INDEX").unwrap_or_default();
                return Pre::Unmodelled(format!(
                    "engine-specific index `{name}` (columnstore, XML or spatial)"
                ));
            }
        }
        _ => {}
    }
    let is_table = w(0) == "CREATE" && w(1) == "TABLE";
    let is_index =
        w(0) == "CREATE" && matches!(w(1), "INDEX" | "UNIQUE" | "NONCLUSTERED" | "CLUSTERED");
    let is_alter_add = w(0) == "ALTER" && w(1) == "TABLE";
    let is_view = w(0) == "CREATE" && w(1) == "VIEW";
    if !(is_table || is_index || is_alter_add || is_view) {
        return Pre::Parse(s.text.clone());
    }
    let mut toks = toks;
    let mut notes = Vec::new();
    let mut lost = Vec::new();
    let mut computed_cols = Vec::new();
    if is_view {
        // `WITH SCHEMABINDING` and friends before AS
        let mut out = Vec::new();
        let mut i = 0;
        let mut seen_as = false;
        while i < toks.len() {
            if toks[i].is_word("AS") {
                seen_as = true;
            }
            if !seen_as && toks[i].is_word("WITH") {
                // WITH opt[, opt]* up to AS
                let mut k = i;
                while k < toks.len() && !toks[k].is_word("AS") {
                    k += 1;
                }
                lost.push(format!(
                    "view option `{}`",
                    render(&toks[i..k])
                        .split_whitespace()
                        .collect::<Vec<_>>()
                        .join(" ")
                ));
                i = k;
                continue;
            }
            out.push(toks[i].clone());
            i += 1;
        }
        toks = out;
    } else {
        let label = if is_table {
            name_after(&toks, "TABLE").map(|n| format!("table `{n}`"))
        } else if is_index {
            name_after(&toks, "INDEX").map(|n| format!("index `{n}`"))
        } else {
            name_after(&toks, "TABLE").map(|n| format!("constraints of table `{n}`"))
        }
        .unwrap_or_else(|| "a statement".into());
        // `WITH CHECK ADD CONSTRAINT`: the trust flag is not a design choice
        let toks_nc = drop_with_check(&toks);
        let st = strip_storage(&toks_nc);
        toks = st.toks;
        if !st.removed.is_empty() {
            lost.push(format!(
                "storage and index options ({}) of {label}",
                st.removed.join(", ")
            ));
        }
        if is_table {
            let (rewritten, computed) = rewrite_computed(&toks);
            toks = rewritten;
            for (c, _) in &computed {
                notes.push(format!(
                    "sqlparser cannot read computed columns; `{c}` was rewritten (its definition is kept in the native option)"
                ));
            }
            computed_cols = computed;
        }
        let (next, n) = rewrite_next_value_for(&toks);
        if n > 0 {
            toks = next;
            notes.push("sqlparser cannot read `NEXT VALUE FOR`; it was read as `nextval()`".into());
        }
    }
    let sql = render(&toks);
    if notes.is_empty() && lost.is_empty() && computed_cols.is_empty() && sql == s.text {
        Pre::Parse(sql)
    } else {
        Pre::Rewritten {
            sql,
            notes,
            lost,
            computed: computed_cols,
        }
    }
}

/// `WITH CHECK` / `WITH NOCHECK` right after `ALTER TABLE name`.
fn drop_with_check(toks: &[Tok]) -> Vec<Tok> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < toks.len() {
        if toks[i].is_word("WITH") {
            let j = skip_space(toks, i + 1);
            if toks
                .get(j)
                .is_some_and(|t| t.is_word("CHECK") || t.is_word("NOCHECK"))
            {
                i = j + 1;
                out.push(Tok {
                    kind: Kind::Space,
                    text: " ".into(),
                });
                continue;
            }
        }
        out.push(toks[i].clone());
        i += 1;
    }
    out
}

/// Computed columns (`[c] AS (expr) PERSISTED`) become `[c] int`; returns the
/// names rewritten. (The expression is dropped: see the report.)
fn rewrite_computed(toks: &[Tok]) -> (Vec<Tok>, Vec<(String, String)>) {
    let mut out: Vec<Tok> = Vec::new();
    let mut names = Vec::new();
    let mut depth = 0;
    let mut i = 0;
    let mut at_item_start = false;
    while i < toks.len() {
        let t = &toks[i];
        if t.is_sym('(') {
            depth += 1;
            out.push(t.clone());
            i += 1;
            at_item_start = depth == 1;
            continue;
        }
        if t.is_sym(')') {
            depth -= 1;
        }
        if t.is_sym(',') && depth == 1 {
            out.push(t.clone());
            i += 1;
            at_item_start = true;
            continue;
        }
        if at_item_start && t.kind == Kind::Space {
            out.push(t.clone());
            i += 1;
            continue;
        }
        if at_item_start && matches!(t.kind, Kind::Word | Kind::Quoted) {
            let j = skip_space(toks, i + 1);
            if toks.get(j).is_some_and(|x| x.is_word("AS")) && !t.is_word("CONSTRAINT") {
                let k = skip_space(toks, j + 1);
                if toks.get(k).is_some_and(|x| x.is_sym('(')) {
                    let mut end = close_of(toks, k);
                    let mut native_end = end;
                    // PERSISTED, NOT NULL, NULL follow the expression
                    loop {
                        let n = skip_space(toks, end);
                        match toks.get(n) {
                            Some(x) if x.is_word("PERSISTED") => {
                                end = n + 1;
                                native_end = end;
                            }
                            Some(x) if x.is_word("NOT") => {
                                end = skip_space(toks, n + 1) + 1;
                            }
                            Some(x) if x.is_word("NULL") => end = n + 1,
                            _ => break,
                        }
                    }
                    names.push((
                        t.text.trim_matches(['[', ']', '"']).to_string(),
                        render(&toks[j..native_end]),
                    ));
                    out.push(t.clone());
                    out.push(Tok {
                        kind: Kind::Word,
                        text: " int".into(),
                    });
                    i = end;
                    at_item_start = false;
                    continue;
                }
            }
        }
        at_item_start = false;
        out.push(t.clone());
        i += 1;
    }
    (out, names)
}

/// `EXEC sp_addextendedproperty @name = N'MS_Description', @value = N'...',
/// @level0type = N'SCHEMA', @level0name = N'dbo', @level1type = N'TABLE',
/// @level1name = N'T' [, @level2type = N'COLUMN', @level2name = N'c']`.
fn exec(toks: &[Tok]) -> Pre {
    let proc_name = {
        let mut i = skip_space(toks, 0);
        i = skip_space(toks, i + 1);
        let mut name = String::new();
        while i < toks.len() && (toks[i].kind == Kind::Word || toks[i].is_sym('.')) {
            name.push_str(&toks[i].text.to_lowercase());
            i += 1;
        }
        name
    };
    if proc_name != "sp_addextendedproperty" && proc_name != "sys.sp_addextendedproperty" {
        return Pre::Unmodelled(format!("`EXEC {proc_name}`"));
    }
    let mut args: Vec<(String, String)> = Vec::new();
    let mut i = 0;
    while i < toks.len() {
        if toks[i].kind == Kind::Word && toks[i].text.starts_with('@') {
            let name = toks[i].text.trim_start_matches('@').to_lowercase();
            let mut j = skip_space(toks, i + 1);
            if toks.get(j).is_some_and(|t| t.is_sym('=')) {
                j = skip_space(toks, j + 1);
                // N'text'
                if toks.get(j).is_some_and(|t| t.is_word("N"))
                    && toks.get(j + 1).is_some_and(|t| t.kind == Kind::Str)
                {
                    j += 1;
                }
                if let Some(v) = toks.get(j) {
                    let value = match v.kind {
                        Kind::Str => v.text[1..v.text.len() - 1].replace("''", "'"),
                        _ => v.text.clone(),
                    };
                    args.push((name, value));
                    i = j + 1;
                    continue;
                }
            }
        }
        i += 1;
    }
    let get = |k: &str| args.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone());
    let name = get("name").unwrap_or_default();
    if !name.eq_ignore_ascii_case("MS_Description") {
        return Pre::Unmodelled(format!("extended property `{name}`"));
    }
    let (Some(text), Some(schema), Some(table)) =
        (get("value"), get("level0name"), get("level1name"))
    else {
        return Pre::Unmodelled("a description that is not on a table or column".into());
    };
    if !get("level1type")
        .is_some_and(|t| t.eq_ignore_ascii_case("TABLE") || t.eq_ignore_ascii_case("VIEW"))
    {
        return Pre::Unmodelled("a description of an object the model does not hold".into());
    }
    Pre::Describe {
        schema: Some(schema),
        table,
        column: get("level2name"),
        text,
    }
}

// ---------------------------------------------------------------------
// types

fn map_type(text: &str) -> Mapped {
    let (base, args, non_numeric) = type_parts(text);
    let verbatim = text
        .to_lowercase()
        .replace(['[', ']', '"'], "")
        .replace(" (", "(");
    let m = |ty: &'static str| Mapped::of(ty);
    let max = non_numeric; // `(max)`
    match base.as_str() {
        "bit" => m("boolean"),
        "tinyint" => Mapped {
            bits: Some(8),
            native: Some("tinyint".into()),
            ..m("integer")
        },
        "smallint" => Mapped {
            bits: Some(16),
            ..m("integer")
        },
        "int" | "integer" => Mapped {
            bits: Some(32),
            ..m("integer")
        },
        "bigint" => Mapped {
            bits: Some(64),
            ..m("integer")
        },
        "decimal" | "numeric" => Mapped {
            precision: args.first().copied().or(Some(18)),
            scale: args.get(1).copied().or(Some(0)),
            ..m("decimal")
        },
        "money" => Mapped {
            precision: Some(19),
            scale: Some(4),
            native: Some("money".into()),
            ..m("decimal")
        },
        "smallmoney" => Mapped {
            precision: Some(10),
            scale: Some(4),
            native: Some("smallmoney".into()),
            ..m("decimal")
        },
        "real" => Mapped {
            bits: Some(32),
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
        "varchar" | "char" | "nvarchar" | "nchar" => Mapped {
            length: if max { None } else { args.first().copied() },
            // keep the unicode / fixed-width spelling
            native: (base != "varchar")
                .then(|| verbatim.clone())
                .or_else(|| max.then(|| verbatim.clone())),
            ..m("string")
        },
        "text" | "ntext" => Mapped {
            native: Some(base.clone()),
            ..m("string")
        },
        "xml" => Mapped {
            native: Some("xml".into()),
            ..m("string")
        },
        "binary" | "varbinary" => Mapped {
            length: if max { None } else { args.first().copied() },
            native: max.then(|| verbatim.clone()),
            ..m("binary")
        },
        "image" => Mapped {
            native: Some("image".into()),
            ..m("binary")
        },
        "rowversion" | "timestamp" => Mapped {
            native: Some(base.clone()),
            ..m("binary")
        },
        "date" => m("date"),
        "time" => Mapped {
            timezone: Some(false),
            native: args.first().map(|_| verbatim.clone()),
            ..m("time")
        },
        "datetime" | "smalldatetime" => Mapped {
            timezone: Some(false),
            native: Some(base.clone()),
            ..m("datetime")
        },
        "datetime2" => Mapped {
            timezone: Some(false),
            native: args.first().map(|_| verbatim.clone()),
            ..m("datetime")
        },
        "datetimeoffset" => Mapped {
            timezone: Some(true),
            native: args.first().map(|_| verbatim.clone()),
            ..m("datetime")
        },
        "uniqueidentifier" => m("uuid"),
        "json" => m("json"),
        _ => Mapped {
            native: Some(verbatim),
            unknown: true,
            ..m("string")
        },
    }
}

/// What [`apply_native_type`] learned besides the Logical type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TypeMapping {
    /// The type is not modelled: the column is a string with the native type.
    pub unknown: bool,
}

/// For live readers (`kpdb-introspect`): map a type as the catalog describes
/// it (`nvarchar(255)`, `decimal(12,2)`, `varchar(max)`) onto `col`, with the
/// same rules as the DDL reader so both give the same Project.
pub fn apply_native_type(text: &str, col: &mut SourceColumn) -> TypeMapping {
    let m = map_type(text);
    m.apply(col);
    TypeMapping { unknown: m.unknown }
}

/// For live readers: a default as `sys.default_constraints` prints it
/// (`((0))`, `(newid())`), read with the DDL reader's rules.
pub fn default_from_text(text: &str, ty: &str) -> SourceDefault {
    ddl::default_from_text(&MsSqlDialect {}, text, ty)
}

/// For live readers: a check expression rendered as the DDL reader does.
pub fn check_expression(text: &str) -> String {
    ddl::check_from_text(&MsSqlDialect {}, text)
}

/// For live readers: a view from its stored `CREATE VIEW` text, as the DDL
/// reader reads it. Unqualified names read are in `schema`.
pub fn view_from_text(sql: &str, schema: &str) -> Option<SourceView> {
    ddl::view_from_text(&MsSqlDialect {}, sql, Some(schema))
}

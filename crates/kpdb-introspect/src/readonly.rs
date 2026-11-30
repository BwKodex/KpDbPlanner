//! The read-only guard. Every statement a reader sends goes through
//! [`check`] first, so a reader (or a later change to one) cannot issue a
//! write by accident. It is the first of three layers: the connection is
//! also opened read-only (PostgreSQL: a read-only transaction; SQLite: a
//! read-only handle with `query_only`), so the server refuses writes the
//! guard missed.

use std::fmt;

/// The SQL Dialect being guarded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dialect {
    Postgres,
    Sqlite,
    /// MySQL and MariaDB.
    Mysql,
    /// SQL Server (T-SQL).
    Mssql,
}

/// A statement that was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refused {
    pub reason: String,
}

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "refused a statement that is not read-only: {}",
            self.reason
        )
    }
}

impl std::error::Error for Refused {}

/// Words that never occur in a catalog read (matched as whole words, outside
/// quotes and comments).
const FORBIDDEN: &[&str] = &[
    "insert",
    "update",
    "delete",
    "merge",
    "drop",
    "create",
    "alter",
    "truncate",
    "into",
    "call",
    "grant",
    "revoke",
    "vacuum",
    "attach",
    "detach",
    "reindex",
    "listen",
    "notify",
    "execute",
    "prepare",
    "commit",
    "rollback",
    "savepoint",
    "nextval",
    "setval",
    "set_config",
    "pg_terminate_backend",
    "pg_cancel_backend",
    "pg_reload_conf",
    "lo_import",
    "lo_export",
    "lo_unlink",
    "pg_advisory_lock",
    "load_extension",
    "lo_get",
    "lo_put",
    "lo_create",
    "lo_creat",
    "lo_from_bytea",
    "lo_truncate",
    "lo_open",
    "pg_stat_file",
    "pg_rotate_logfile",
    "query_to_xml",
    "openjson",
    "openquery",
    "fn_get_audit_file",
    "fn_xe_file_target_read_file",
    "fn_trace_gettable",
    "sp_configure",
    "sp_makewebtask",
    "sys_exec",
    "sys_eval",
];

/// Function families refused by prefix: server-side file reads and listings,
/// links to other servers, sleeping, extended procedures, OLE automation.
const FORBIDDEN_PREFIXES: &[&str] = &[
    "pg_read_", "pg_ls_", "pg_file_", "pg_sleep", "dblink", "xp_", "sp_oa",
];

/// Words that are keywords at statement level but also ordinary column,
/// alias or function names. After a `select` they can only be a name, so
/// they are refused only where they could be the keyword: a name is
/// qualified (`t.lock`, `lock.x`), an alias (`AS lock`) or, for `replace`,
/// the function call `replace(`. Quoted identifiers never get here (they
/// are blanked first). Writes stay refused by the rest of the list, the
/// leading-word rule, the one-statement rule and the read-only connection.
const AMBIGUOUS: &[&str] = &["copy", "do", "replace", "analyze", "lock", "begin"];

/// `_to_xml` families run a query or read a table from a string.
fn forbidden_word(w: &str) -> bool {
    FORBIDDEN_PREFIXES.iter().any(|p| w.starts_with(p)) || w.contains("_to_xml")
}

/// Words that only matter for one Dialect (a second list on top of
/// [`FORBIDDEN`]).
fn dialect_forbidden(dialect: Dialect) -> &'static [&'static str] {
    match dialect {
        Dialect::Mysql => &[
            "outfile",
            "dumpfile",
            "get_lock",
            "release_lock",
            "release_all_locks",
            "sleep",
            "benchmark",
            "load_file",
            "load",
            "set",
            "handler",
            "flush",
            "kill",
            "shutdown",
            "rename",
            "optimize",
            "repair",
            "install",
            "uninstall",
            "reset",
            "purge",
        ],
        Dialect::Mssql => &[
            "exec",
            "sp_executesql",
            "xp_cmdshell",
            "openrowset",
            "opendatasource",
            "openquery",
            "waitfor",
            "shutdown",
            "use",
            "set",
            "declare",
            "kill",
            "bulk",
            "backup",
            "restore",
            "dbcc",
            "deny",
            "print",
            "raiserror",
            "throw",
            "reconfigure",
            "checkpoint",
        ],
        Dialect::Postgres | Dialect::Sqlite => &[],
    }
}

/// PRAGMAs that only report (the only ones a SQLite reader may use).
const SQLITE_PRAGMAS: &[&str] = &[
    "table_info",
    "table_xinfo",
    "table_list",
    "index_list",
    "index_info",
    "index_xinfo",
    "foreign_key_list",
    "database_list",
    "collation_list",
    "data_version",
];

/// The statement with comments removed and every quoted string or
/// identifier replaced by `''`, so word checks cannot be fooled by text.
fn code_only(dialect: Dialect, sql: &str) -> Result<String, Refused> {
    let mysql = dialect == Dialect::Mysql;
    let cs: Vec<char> = sql.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < cs.len() {
        let c = cs[i];
        match c {
            // MySQL: `--` starts a comment only before whitespace (or the
            // end); `1--1` is arithmetic, and what follows it is code.
            '-' if cs.get(i + 1) == Some(&'-')
                && (!mysql
                    || cs
                        .get(i + 2)
                        .is_none_or(|c| c.is_whitespace() || c.is_control())) =>
            {
                while i < cs.len() && cs[i] != '\n' {
                    i += 1;
                }
            }
            '#' if mysql => {
                while i < cs.len() && cs[i] != '\n' {
                    i += 1;
                }
            }
            // `/*! ... */` and MariaDB's `/*M! ... */` are executed as SQL
            '/' if mysql
                && cs.get(i + 1) == Some(&'*')
                && (cs.get(i + 2) == Some(&'!')
                    || (cs.get(i + 2) == Some(&'M') && cs.get(i + 3) == Some(&'!'))) =>
            {
                return Err(Refused {
                    reason: "executable comment".into(),
                });
            }
            '/' if cs.get(i + 1) == Some(&'*') => {
                i += 2;
                while i < cs.len() && !(cs[i] == '*' && cs.get(i + 1) == Some(&'/')) {
                    i += 1;
                }
                i += 2;
                out.push(' ');
            }
            '\'' | '"' | '`' | '[' if c != '[' || dialect == Dialect::Mssql => {
                let q = if c == '[' { ']' } else { c };
                i += 1;
                loop {
                    match cs.get(i) {
                        // MySQL: a backslash escapes the next character
                        // inside '...' and "..."
                        Some('\\') if mysql && q != '`' => i += 2,
                        None => {
                            return Err(Refused {
                                reason: "unterminated quote".into(),
                            })
                        }
                        Some(&x) if x == q => {
                            if cs.get(i + 1) == Some(&q) {
                                i += 2;
                            } else {
                                i += 1;
                                break;
                            }
                        }
                        Some(_) => i += 1,
                    }
                }
                out.push_str("''");
            }
            '$' if cs.get(i + 1) == Some(&'$') => {
                return Err(Refused {
                    reason: "dollar-quoted text".into(),
                });
            }
            _ => {
                out.push(c);
                i += 1;
            }
        }
    }
    Ok(out)
}

/// A word with what surrounds it: the previous word, and the nearest
/// non-space characters on each side.
struct Tok {
    word: String,
    prev_word: Option<String>,
    before: Option<char>,
    after: Option<char>,
}

fn tokens(code: &str) -> Vec<Tok> {
    let cs: Vec<char> = code.chars().collect();
    let is_word = |c: char| c.is_alphanumeric() || c == '_';
    let mut out: Vec<Tok> = Vec::new();
    let mut i = 0;
    while i < cs.len() {
        if !is_word(cs[i]) {
            i += 1;
            continue;
        }
        let start = i;
        while i < cs.len() && is_word(cs[i]) {
            i += 1;
        }
        out.push(Tok {
            word: cs[start..i].iter().collect::<String>().to_lowercase(),
            prev_word: out.last().map(|t| t.word.clone()),
            before: cs[..start]
                .iter()
                .rev()
                .find(|c| !c.is_whitespace())
                .copied(),
            after: cs[i..].iter().find(|c| !c.is_whitespace()).copied(),
        });
    }
    out
}

/// May this ambiguous word stand where it is (see [`AMBIGUOUS`])?
fn used_as_name(t: &Tok) -> bool {
    t.before == Some('.')
        || t.after == Some('.')
        || t.prev_word.as_deref() == Some("as")
        || (t.word == "replace" && t.after == Some('('))
}

fn words(code: &str) -> Vec<String> {
    code.split(|c: char| !(c.is_alphanumeric() || c == '_'))
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect()
}

/// `Ok` when `sql` is a single read-only statement.
pub fn check(dialect: Dialect, sql: &str) -> Result<(), Refused> {
    let code = code_only(dialect, sql)?;
    let code = code.trim();
    let code = code.strip_suffix(';').unwrap_or(code).trim_end();
    if code.contains(';') {
        return Err(Refused {
            reason: "more than one statement".into(),
        });
    }
    let ws = words(code);
    let Some(first) = ws.first() else {
        return Err(Refused {
            reason: "empty statement".into(),
        });
    };
    match (dialect, first.as_str()) {
        (_, "select" | "with") => {}
        (Dialect::Postgres | Dialect::Mysql, "show") => {}
        (Dialect::Sqlite, "pragma") => {
            if code.contains('=') {
                return Err(Refused {
                    reason: "PRAGMA with a value changes settings".into(),
                });
            }
            match ws.get(1) {
                Some(p) if SQLITE_PRAGMAS.contains(&p.as_str()) => {}
                other => {
                    return Err(Refused {
                        reason: format!("PRAGMA `{}` is not on the read-only list", {
                            other.cloned().unwrap_or_default()
                        }),
                    })
                }
            }
        }
        (_, w) => {
            return Err(Refused {
                reason: format!("`{w}` does not start a read"),
            })
        }
    }
    // A leading pragma is already vetted; skip the word list for it (its
    // argument may legitimately be any identifier).
    if first != "pragma" {
        let extra = dialect_forbidden(dialect);
        let toks = tokens(code);
        if let Some(w) = toks
            .iter()
            .find(|t| {
                let w = t.word.as_str();
                FORBIDDEN.contains(&w)
                    || extra.contains(&w)
                    || forbidden_word(w)
                    || (AMBIGUOUS.contains(&w) && !used_as_name(t))
            })
            .map(|t| &t.word)
        {
            return Err(Refused {
                reason: format!("`{w}` is not allowed in a read"),
            });
        }
    }
    Ok(())
}

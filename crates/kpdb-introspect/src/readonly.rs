//! The read-only guard. Every statement a reader sends goes through
//! [`check`] first, so a reader (or a later change to one) cannot issue a
//! write by accident. It is the first of three layers: the connection is
//! also opened read-only (PostgreSQL: a read-only transaction; SQLite: a
//! read-only handle with `query_only`), so the server refuses writes the
//! guard missed.

use std::fmt;

/// The SQL flavour being guarded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Engine {
    Postgres,
    Sqlite,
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
    "copy",
    "call",
    "do",
    "grant",
    "revoke",
    "vacuum",
    "attach",
    "detach",
    "replace",
    "reindex",
    "analyze",
    "lock",
    "listen",
    "notify",
    "execute",
    "prepare",
    "begin",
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
];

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
fn code_only(sql: &str) -> Result<String, Refused> {
    let cs: Vec<char> = sql.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < cs.len() {
        let c = cs[i];
        match c {
            '-' if cs.get(i + 1) == Some(&'-') => {
                while i < cs.len() && cs[i] != '\n' {
                    i += 1;
                }
            }
            '/' if cs.get(i + 1) == Some(&'*') => {
                i += 2;
                while i < cs.len() && !(cs[i] == '*' && cs.get(i + 1) == Some(&'/')) {
                    i += 1;
                }
                i += 2;
                out.push(' ');
            }
            '\'' | '"' | '`' => {
                let q = c;
                i += 1;
                loop {
                    match cs.get(i) {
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

fn words(code: &str) -> Vec<String> {
    code.split(|c: char| !(c.is_alphanumeric() || c == '_'))
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect()
}

/// `Ok` when `sql` is a single read-only statement.
pub fn check(engine: Engine, sql: &str) -> Result<(), Refused> {
    let code = code_only(sql)?;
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
    match (engine, first.as_str()) {
        (_, "select" | "with") => {}
        (Engine::Postgres, "show") => {}
        (Engine::Sqlite, "pragma") => {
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
        if let Some(w) = ws.iter().find(|w| FORBIDDEN.contains(&w.as_str())) {
            return Err(Refused {
                reason: format!("`{w}` is not allowed in a read"),
            });
        }
    }
    Ok(())
}

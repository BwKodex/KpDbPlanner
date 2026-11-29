//! Finding and opening a live Source's connection.
//!
//! The manifest only *names* a connection (`connection = "prod"`); the
//! secret never lives in it. The location (a URL, or for SQLite a file) is
//! looked up, first match wins, in:
//! 1. the `--url` flag of `kpdb import`;
//! 2. the environment variable `KPDB_URL_<NAME>` (`NAME` is the connection
//!    name, or the Source name without one, uppercased, other characters
//!    `_`);
//! 3. `KPDB_URL`;
//! 4. PostgreSQL only: the libpq variables `PGHOST`, `PGPORT`, `PGUSER`,
//!    `PGPASSWORD`, `PGDATABASE`;
//! 5. SQLite only: the Source's `path`.
//!
//! (An OS-keychain store is the app's job, not the CLI's.)

use std::path::Path;

use crate::mssql_reader::MssqlReader;
use crate::mysql_reader::{Flavour, MysqlReader};
use crate::postgres_reader::PostgresReader;
use crate::sqlite_reader::SqliteReader;
use crate::{CatalogReader, IntrospectError};

/// What a Source says about where its database is.
#[derive(Debug, Clone, Copy)]
pub struct Request<'a> {
    pub source: &'a str,
    pub dialect: &'a str,
    /// `connection` of the manifest: a name, not a secret.
    pub connection: Option<&'a str>,
    /// `--url`.
    pub url: Option<&'a str>,
    /// `path` of the manifest (a SQLite file), already resolved against the
    /// Project folder by the caller.
    pub path: Option<&'a str>,
}

/// The variable name for a connection or Source name.
pub fn env_name(name: &str) -> String {
    let up: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_uppercase()
            } else {
                '_'
            }
        })
        .collect();
    format!("KPDB_URL_{up}")
}

/// The location of the database; `env` reads the environment (injectable
/// for tests).
pub fn resolve_location(
    r: &Request<'_>,
    env: &dyn Fn(&str) -> Option<String>,
) -> Result<String, IntrospectError> {
    if let Some(u) = r.url {
        return Ok(u.to_string());
    }
    let named = env_name(r.connection.unwrap_or(r.source));
    if let Some(v) = env(&named).filter(|v| !v.is_empty()) {
        return Ok(v);
    }
    if let Some(v) = env("KPDB_URL").filter(|v| !v.is_empty()) {
        return Ok(v);
    }
    match r.dialect {
        "postgresql" => {
            let parts: Vec<String> = [
                ("host", "PGHOST"),
                ("port", "PGPORT"),
                ("user", "PGUSER"),
                ("password", "PGPASSWORD"),
                ("dbname", "PGDATABASE"),
            ]
            .iter()
            .filter_map(|(k, var)| {
                env(var)
                    .filter(|v| !v.is_empty())
                    .map(|v| format!("{k}='{}'", v.replace('\\', "\\\\").replace('\'', "\\'")))
            })
            .collect();
            if env("PGHOST").is_some() || env("PGDATABASE").is_some() {
                return Ok(parts.join(" "));
            }
        }
        "sqlite" => {
            if let Some(p) = r.path {
                return Ok(p.to_string());
            }
        }
        _ => {}
    }
    Err(IntrospectError::BadConnection(format!(
        "source `{}` has no connection: pass --url, or set {named} (or KPDB_URL{})",
        r.source,
        match r.dialect {
            "postgresql" => ", or the PG* variables",
            "sqlite" => ", or give the Source a `path`",
            _ => "",
        }
    )))
}

/// The dialects that have a live reader.
pub const DIALECTS: &[&str] = &[
    crate::postgres_reader::DIALECT,
    crate::sqlite_reader::DIALECT,
    crate::mysql_reader::DIALECT,
    crate::mysql_reader::MARIADB,
    crate::mssql_reader::DIALECT,
];

/// Open the reader for `dialect` at `location` (see [`resolve_location`]).
pub fn connect(dialect: &str, location: &str) -> Result<Box<dyn CatalogReader>, IntrospectError> {
    match dialect {
        crate::postgres_reader::DIALECT => Ok(Box::new(PostgresReader::connect(location)?)),
        crate::sqlite_reader::DIALECT => {
            let path = location
                .strip_prefix("sqlite://")
                .or_else(|| location.strip_prefix("sqlite:"))
                .unwrap_or(location);
            Ok(Box::new(SqliteReader::open(Path::new(path))?))
        }
        crate::mssql_reader::DIALECT => Ok(Box::new(MssqlReader::connect(location)?)),
        d @ (crate::mysql_reader::DIALECT | crate::mysql_reader::MARIADB) => {
            let reader = MysqlReader::connect(location)?;
            let (want, found) = match d {
                crate::mysql_reader::DIALECT => (Flavour::Mysql, "MariaDB"),
                _ => (Flavour::Mariadb, "MySQL"),
            };
            if reader.flavour() != want {
                // the two read differently (defaults, foreign key actions,
                // JSON, sequences): do not mislabel the Project
                return Err(IntrospectError::BadConnection(format!(
                    "the source says `{d}` but the server is {found}; change the source's dialect"
                )));
            }
            Ok(Box::new(reader))
        }
        other => Err(IntrospectError::BadConnection(format!(
            "no live reader for dialect `{other}` yet (available: {})",
            DIALECTS.join(", ")
        ))),
    }
}

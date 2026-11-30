//! Live introspection: read a running database's catalog into a
//! [`SourceModel`](kpdb_core::import::model::SourceModel) behind one shared
//! interface ([`CatalogReader`]). Heavy driver dependencies live in this
//! crate so `kpdb-core` stays light; the CLI connects the two.
//!
//! What every reader promises:
//! * **read-only**: each statement passes [`readonly::check`] and the
//!   connection itself is read-only;
//! * **batched**: tables are read a batch at a time (`ReadOptions::batch_size`),
//!   so a database with thousands of tables is a few dozen queries, not
//!   tens of thousands;
//! * **progress and cancellation**: after the listing and after every batch
//!   the reader reports [`Progress`] and checks the [`CancelToken`]; a
//!   cancelled read returns `Err(Cancelled)` and produces no result at all,
//!   so nothing downstream can touch the Project;
//! * **filters**: include and exclude patterns (same syntax as the
//!   manifest's) are applied to the listing, before any detail is read.
//!
//! Readers return a `ReadResult` like the DDL readers do: problems with
//! single objects are Diagnostics (KP1250-KP1299), not errors.
//!
//! A new dialect (MySQL, MariaDB, MSSQL) implements [`CatalogReader`], gets
//! its statements checked by [`readonly::check`] (add an [`readonly::Dialect`]
//! variant) and is wired in [`connect`].

pub mod connect;
pub mod filter;
pub mod mssql_reader;
pub mod mysql_reader;
pub mod postgres_reader;
pub mod readonly;
pub mod sqlite_reader;

use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use kpdb_core::import::ReadResult;
use kpdb_core::{Diagnostic, Severity};

pub use connect::{connect, resolve_location, Request};
pub use filter::Filter;

/// Diagnostic codes of live introspection (KP1250-KP1299).
pub mod codes {
    /// The database could not be reached or refused the login.
    pub const CONNECT_FAILED: &str = "KP1250";
    /// A query failed (permissions, version, a broken catalog).
    pub const QUERY_FAILED: &str = "KP1251";
    /// The read was cancelled; nothing was imported.
    pub const CANCELLED: &str = "KP1252";
    /// A catalog entry the model cannot express; listed, not imported.
    pub const NOT_IMPORTED: &str = "KP1253";
    /// A statement was refused by the read-only guard (a bug in a reader).
    pub const NOT_READ_ONLY: &str = "KP1254";
    /// The connection setting is missing or malformed.
    pub const BAD_CONNECTION: &str = "KP1255";
}

/// What to read, and how.
#[derive(Debug, Clone)]
pub struct ReadOptions {
    /// Only objects matching one of these patterns (empty: all).
    pub include: Vec<String>,
    /// Never objects matching one of these; wins over `include`.
    pub exclude: Vec<String>,
    /// Tables per catalog query round.
    pub batch_size: usize,
}

impl Default for ReadOptions {
    fn default() -> Self {
        ReadOptions {
            include: Vec::new(),
            exclude: Vec::new(),
            batch_size: 500,
        }
    }
}

/// How far a read has come.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Progress {
    /// The listing is done: this many objects will be read.
    Listed { total: usize },
    /// `done` of `total` objects are read.
    Reading { done: usize, total: usize },
}

/// A flag a caller (a Ctrl-C handler, a Cancel button) sets to stop a read.
#[derive(Debug, Clone, Default)]
pub struct CancelToken(Arc<AtomicBool>);

impl CancelToken {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn cancel(&self) {
        self.0.store(true, Ordering::SeqCst);
    }
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
}

/// The caller's side of a running read: progress out, cancellation in.
pub struct Control<'a> {
    pub cancel: &'a CancelToken,
    pub progress: &'a mut dyn FnMut(&Progress),
}

impl Control<'_> {
    /// Report progress, then stop if the read was cancelled. Readers call
    /// this between batches.
    pub fn tick(&mut self, p: Progress) -> Result<(), IntrospectError> {
        (self.progress)(&p);
        self.check()
    }
    pub fn check(&self) -> Result<(), IntrospectError> {
        if self.cancel.is_cancelled() {
            Err(IntrospectError::Cancelled)
        } else {
            Ok(())
        }
    }
}

/// Why a read produced nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IntrospectError {
    /// The caller cancelled; no partial result is returned.
    Cancelled,
    Connect(String),
    Query(String),
    /// A reader tried to send a statement that is not read-only.
    NotReadOnly(readonly::Refused),
    BadConnection(String),
}

impl IntrospectError {
    pub fn to_diagnostic(&self) -> Diagnostic {
        let (code, message) = match self {
            IntrospectError::Cancelled => (codes::CANCELLED, "cancelled; nothing imported".into()),
            IntrospectError::Connect(m) => (codes::CONNECT_FAILED, format!("cannot connect: {m}")),
            IntrospectError::Query(m) => (codes::QUERY_FAILED, format!("query failed: {m}")),
            IntrospectError::NotReadOnly(r) => (codes::NOT_READ_ONLY, r.to_string()),
            IntrospectError::BadConnection(m) => (codes::BAD_CONNECTION, m.clone()),
        };
        Diagnostic {
            severity: Severity::Error,
            code,
            message,
            file: None,
            line: None,
            id_path: None,
        }
    }
}

impl fmt::Display for IntrospectError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.to_diagnostic().message)
    }
}

impl std::error::Error for IntrospectError {}

impl From<readonly::Refused> for IntrospectError {
    fn from(r: readonly::Refused) -> Self {
        IntrospectError::NotReadOnly(r)
    }
}

/// The shared interface of every live reader.
pub trait CatalogReader {
    /// The Dialect name the Project uses (`postgresql`, `sqlite`, ...).
    fn dialect(&self) -> &'static str;

    /// Read the catalog. Never writes to the database.
    fn read(
        &mut self,
        opts: &ReadOptions,
        ctl: &mut Control<'_>,
    ) -> Result<ReadResult, IntrospectError>;
}

/// A diagnostic about one catalog object, shared by the readers.
pub(crate) fn diag(
    severity: Severity,
    code: &'static str,
    message: String,
    id_path: Option<String>,
) -> Diagnostic {
    Diagnostic {
        severity,
        code,
        message,
        file: None,
        line: None,
        id_path,
    }
}

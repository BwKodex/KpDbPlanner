//! The connection manager (#48). A saved connection is a name plus the
//! non-secret parts of where a database is (dialect, host, port, database,
//! user); those live in the app settings (`connections.list`), never in a
//! Project or a sync file. The password lives in the OS keychain, behind
//! [`SecretStore`] so tests can use [`MemorySecrets`].
//!
//! A Project's `[sources.<name>]` refers to a connection by name only
//! (`connection = "prod"`). When an import runs, the app asks
//! [`Connections::location`] for the resolved location string (a URL with
//! the password, or a SQLite path) and hands it to
//! `kpdb_introspect::connect`; the string is never stored or logged.
//!
//! Codes: KP1620 invalid connection, KP1621 unknown connection, KP1622
//! keychain failure, KP1623 settings could not be written.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::settings::Settings;

pub const BAD_CONNECTION: &str = "KP1620";
pub const NO_CONNECTION: &str = "KP1621";
pub const KEYCHAIN_FAILED: &str = "KP1622";
pub const SETTINGS_FAILED: &str = "KP1623";

/// The settings key holding the saved connections.
pub const LIST_KEY: &str = "connections.list";

/// The secret store refused or failed (the OS keychain said no).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SecretError(pub String);

impl std::fmt::Display for SecretError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for SecretError {}

impl From<keyring::Error> for SecretError {
    fn from(e: keyring::Error) -> Self {
        SecretError(e.to_string())
    }
}

/// Where secrets are kept. Accounts are connection names.
pub trait SecretStore: Send + Sync {
    fn set(&self, account: &str, secret: &str) -> Result<(), SecretError>;
    fn get(&self, account: &str) -> Result<Option<String>, SecretError>;
    /// Deleting a secret that is not there is not an error.
    fn delete(&self, account: &str) -> Result<(), SecretError>;
}

/// An in-memory store for tests.
#[derive(Default)]
pub struct MemorySecrets(Mutex<HashMap<String, String>>);

impl SecretStore for MemorySecrets {
    fn set(&self, account: &str, secret: &str) -> Result<(), SecretError> {
        self.0.lock().unwrap().insert(account.into(), secret.into());
        Ok(())
    }
    fn get(&self, account: &str) -> Result<Option<String>, SecretError> {
        Ok(self.0.lock().unwrap().get(account).cloned())
    }
    fn delete(&self, account: &str) -> Result<(), SecretError> {
        self.0.lock().unwrap().remove(account);
        Ok(())
    }
}

/// The OS keychain through the `keyring` crate: the macOS Keychain, the
/// Windows Credential Manager, the Secret Service on Linux. Entries are
/// stored under `service` and the connection name.
pub struct KeychainSecrets {
    service: String,
}

impl KeychainSecrets {
    pub fn new(service: &str) -> Self {
        KeychainSecrets {
            service: service.into(),
        }
    }

    fn entry(&self, account: &str) -> Result<keyring::Entry, SecretError> {
        Ok(keyring::Entry::new(&self.service, account)?)
    }
}

impl SecretStore for KeychainSecrets {
    fn set(&self, account: &str, secret: &str) -> Result<(), SecretError> {
        Ok(self.entry(account)?.set_password(secret)?)
    }
    fn get(&self, account: &str) -> Result<Option<String>, SecretError> {
        match self.entry(account)?.get_password() {
            Ok(p) => Ok(Some(p)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(e.into()),
        }
    }
    fn delete(&self, account: &str) -> Result<(), SecretError> {
        match self.entry(account)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(e.into()),
        }
    }
}

/// What is saved in settings: everything but the password.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct SavedConnection {
    pub name: String,
    pub dialect: String,
    pub host: Option<String>,
    pub port: Option<u32>,
    /// The database name, or for SQLite the file path.
    pub database: String,
    pub user: Option<String>,
}

/// A connection as listed for the UI: never carries the password.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
pub struct ConnectionDto {
    pub name: String,
    pub dialect: String,
    pub host: Option<String>,
    pub port: Option<u32>,
    pub database: String,
    pub user: Option<String>,
    /// A password is stored in the keychain.
    pub has_secret: bool,
}

/// A connection to save. `password`: `None` keeps the stored one,
/// `Some("")` clears it, anything else replaces it.
#[derive(Clone, Deserialize, TS)]
pub struct ConnectionInput {
    pub name: String,
    pub dialect: String,
    pub host: Option<String>,
    pub port: Option<u32>,
    pub database: String,
    pub user: Option<String>,
    pub password: Option<String>,
}

// The password must never reach a log line through `{:?}`.
impl std::fmt::Debug for ConnectionInput {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ConnectionInput")
            .field("name", &self.name)
            .field("password", &self.password.as_ref().map(|_| "<hidden>"))
            .finish_non_exhaustive()
    }
}

pub struct Connections {
    settings: Arc<Settings>,
    secrets: Arc<dyn SecretStore>,
}

fn err(code: &str, message: String) -> crate::CommandError {
    crate::core::error(code, &message)
}

/// Percent-encode everything but unreserved characters, for URL userinfo.
fn encode(text: &str) -> String {
    let mut out = String::new();
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

impl Connections {
    pub fn new(settings: impl Into<Arc<Settings>>, secrets: Arc<dyn SecretStore>) -> Self {
        Connections {
            settings: settings.into(),
            secrets,
        }
    }

    fn saved(&self) -> Vec<SavedConnection> {
        self.settings.get(LIST_KEY).unwrap_or_default()
    }

    fn dto(&self, c: &SavedConnection) -> ConnectionDto {
        let has_secret = matches!(self.secrets.get(&c.name), Ok(Some(_)));
        ConnectionDto {
            name: c.name.clone(),
            dialect: c.dialect.clone(),
            host: c.host.clone(),
            port: c.port,
            database: c.database.clone(),
            user: c.user.clone(),
            has_secret,
        }
    }

    pub fn list(&self) -> Vec<ConnectionDto> {
        self.saved().iter().map(|c| self.dto(c)).collect()
    }

    pub fn save(&self, input: ConnectionInput) -> Result<ConnectionDto, crate::CommandError> {
        if !kpdb_core::names::is_slug(&input.name) {
            return Err(err(
                BAD_CONNECTION,
                format!(
                    "connection name `{}` must use lowercase letters, digits, `_` and `-`",
                    input.name
                ),
            ));
        }
        if !kpdb_introspect::connect::DIALECTS.contains(&input.dialect.as_str()) {
            return Err(err(
                BAD_CONNECTION,
                format!(
                    "no live reader for dialect `{}` (available: {})",
                    input.dialect,
                    kpdb_introspect::connect::DIALECTS.join(", ")
                ),
            ));
        }
        if input.database.trim().is_empty() {
            return Err(err(BAD_CONNECTION, "a connection needs a database".into()));
        }
        match input.password.as_deref() {
            Some("") => self.secrets.delete(&input.name),
            Some(p) => self.secrets.set(&input.name, p),
            None => Ok(()),
        }
        .map_err(|e| err(KEYCHAIN_FAILED, format!("the OS keychain refused: {e}")))?;
        let saved = SavedConnection {
            name: input.name,
            dialect: input.dialect,
            host: input.host.filter(|h| !h.is_empty()),
            port: input.port,
            database: input.database,
            user: input.user.filter(|u| !u.is_empty()),
        };
        let mut all = self.saved();
        match all.iter_mut().find(|c| c.name == saved.name) {
            Some(slot) => *slot = saved.clone(),
            None => all.push(saved.clone()),
        }
        self.settings
            .set(LIST_KEY, &all)
            .map_err(|e| err(SETTINGS_FAILED, format!("cannot write settings: {e}")))?;
        Ok(self.dto(&saved))
    }

    pub fn delete(&self, name: &str) -> Result<(), crate::CommandError> {
        let mut all = self.saved();
        all.retain(|c| c.name != name);
        self.secrets
            .delete(name)
            .map_err(|e| err(KEYCHAIN_FAILED, format!("the OS keychain refused: {e}")))?;
        self.settings
            .set(LIST_KEY, &all)
            .map_err(|e| err(SETTINGS_FAILED, format!("cannot write settings: {e}")))
    }

    /// The location string for `kpdb_introspect::connect`, with the
    /// password from the keychain. Hand it straight to the reader.
    pub fn location(&self, name: &str) -> Result<String, crate::CommandError> {
        let c = self
            .saved()
            .into_iter()
            .find(|c| c.name == name)
            .ok_or_else(|| err(NO_CONNECTION, format!("no saved connection `{name}`")))?;
        if c.dialect == "sqlite" {
            return Ok(c.database);
        }
        let scheme = match c.dialect.as_str() {
            "postgresql" => "postgres",
            "mssql" => "mssql",
            _ => "mysql",
        };
        let password = self
            .secrets
            .get(name)
            .map_err(|e| err(KEYCHAIN_FAILED, format!("the OS keychain refused: {e}")))?;
        let mut url = format!("{scheme}://");
        if let Some(u) = &c.user {
            url.push_str(&encode(u));
            if let Some(p) = &password {
                url.push(':');
                url.push_str(&encode(p));
            }
            url.push('@');
        }
        url.push_str(c.host.as_deref().unwrap_or("localhost"));
        if let Some(p) = c.port {
            url.push_str(&format!(":{p}"));
        }
        url.push('/');
        url.push_str(&c.database);
        Ok(url)
    }
}

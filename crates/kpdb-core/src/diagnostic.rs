//! The one shared problem type: validation, import reports, sync Plans and
//! parse failures all report through [`Diagnostic`].

use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Error,
    Warning,
}

impl Severity {
    pub fn as_str(self) -> &'static str {
        match self {
            Severity::Error => "error",
            Severity::Warning => "warning",
        }
    }
}

/// Stable diagnostic codes. A code is never reused for a different meaning.
pub mod code {
    pub const SYNTAX: &str = "KP0001";
    pub const NO_PROJECT: &str = "KP0002";
    pub const FORMAT_VERSION: &str = "KP0003";
    pub const SHAPE: &str = "KP0004";
    pub const INVALID_ID: &str = "KP0100";
    pub const UNKNOWN_TYPE: &str = "KP0101";
    pub const UNKNOWN_GROUP: &str = "KP0102";
    pub const DUPLICATE_GROUP_ID: &str = "KP0103";
    pub const UNKNOWN_KEY_FIELD: &str = "KP0104";
    pub const UNKNOWN_FK_TARGET: &str = "KP0105";
    pub const UNKNOWN_ID: &str = "KP0200";
    pub const UNKNOWN_KEY: &str = "KP0900";
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Diagnostic {
    pub severity: Severity,
    pub code: &'static str,
    pub message: String,
    /// Path of the file, relative to the Project folder, with `/` separators.
    pub file: Option<String>,
    /// 1-based line number.
    pub line: Option<u32>,
    /// Dotted Id path, e.g. `invoice.total`.
    pub id_path: Option<String>,
}

impl Diagnostic {
    pub fn is_error(&self) -> bool {
        self.severity == Severity::Error
    }

    /// Human-readable rendering, two lines.
    pub fn render(&self) -> String {
        let mut loc = self.file.clone().unwrap_or_else(|| "<project>".into());
        if let Some(line) = self.line {
            loc.push_str(&format!(":{line}"));
        }
        if let Some(path) = &self.id_path {
            loc.push_str(&format!(" ({path})"));
        }
        format!(
            "{}[{}]: {}\n  --> {}\n",
            self.severity.as_str(),
            self.code,
            self.message,
            loc
        )
    }
}

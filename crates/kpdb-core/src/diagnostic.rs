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
    pub const CONVERT: &str = "KP0005";
    pub const INVALID_ID: &str = "KP0100";
    pub const UNKNOWN_TYPE: &str = "KP0101";
    pub const UNKNOWN_GROUP: &str = "KP0102";
    pub const DUPLICATE_GROUP_ID: &str = "KP0103";
    pub const UNKNOWN_KEY_FIELD: &str = "KP0104";
    pub const UNKNOWN_FK_TARGET: &str = "KP0105";
    pub const INVALID_DIALECT: &str = "KP0106";
    pub const DUPLICATE_CONSTRAINT_ID: &str = "KP0107";
    pub const EMPTY_FIELD_LIST: &str = "KP0108";
    pub const DUPLICATE_KEY_FIELD: &str = "KP0109";
    pub const INAPPLICABLE_ATTRIBUTE: &str = "KP0110";
    pub const INVALID_ATTRIBUTE: &str = "KP0111";
    pub const INVALID_DEFAULT: &str = "KP0112";
    pub const INVALID_IDENTITY: &str = "KP0113";
    pub const INVALID_ACTION: &str = "KP0114";
    pub const FK_ARITY: &str = "KP0115";
    pub const EMPTY_CHECK: &str = "KP0116";
    pub const DUPLICATE_OBJECT_ID: &str = "KP0117";
    pub const UNKNOWN_VIEW_DEPENDENCY: &str = "KP0118";
    pub const UNKNOWN_TRIGGER_TABLE: &str = "KP0119";
    pub const UNKNOWN_ENUM: &str = "KP0120";
    pub const UNKNOWN_SEQUENCE: &str = "KP0121";
    pub const OBJECT_IN_TWO_GROUPS: &str = "KP0122";
    pub const GROUP_CYCLE: &str = "KP0123";
    pub const MIXED_STORAGE: &str = "KP0124";
    pub const GROUP_OBJECT_ID: &str = "KP0125";
    /// A `[sources.<name>]` name is not a slug, so it cannot name a Baseline file.
    pub const INVALID_SOURCE_NAME: &str = "KP0126";
    /// A `[targets.django]` app label is not a plain identifier, so it cannot
    /// name the folder of a generated `models.py`.
    pub const INVALID_APP_LABEL: &str = "KP0127";
    /// Dialect-compatibility warnings; only for a Project's declared Dialects.
    pub const DIALECT_UNSIGNED: &str = "KP0300";
    pub const DIALECT_TIMEZONE: &str = "KP0301";
    pub const DIALECT_ENUM: &str = "KP0302";
    pub const DIALECT_SEQUENCE: &str = "KP0303";
    pub const DIALECT_SET_DEFAULT: &str = "KP0304";
    pub const DIALECT_IDENTITY: &str = "KP0305";
    pub const DIALECT_SMALL_INT: &str = "KP0306";
    pub const FK_TYPE_MISMATCH: &str = "KP0400";
    pub const UNKNOWN_ID: &str = "KP0200";
    pub const UNKNOWN_KEY: &str = "KP0900";
    /// Django export (KP0730-KP0759).
    pub const DJANGO_RENAMED: &str = "KP0730";
    pub const DJANGO_UNSUPPORTED_OBJECT: &str = "KP0731";
    pub const DJANGO_VERSION_LIMIT: &str = "KP0732";
    pub const DJANGO_BAD_VERSION: &str = "KP0738";
    pub const DJANGO_UNKNOWN_APP_GROUP: &str = "KP0739";
    pub const DJANGO_NO_PRIMARY_KEY: &str = "KP0733";
    pub const DJANGO_VIEW_NO_COLUMNS: &str = "KP0737";
    pub const DJANGO_UNSUPPORTED_KEY: &str = "KP0734";
    pub const DJANGO_UNSUPPORTED_FK: &str = "KP0735";
    /// Export could not write its output (KP0700-KP0729: json-schema export).
    pub const EXPORT_IO: &str = "KP0700";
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

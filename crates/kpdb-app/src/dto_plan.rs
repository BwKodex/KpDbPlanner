//! Payloads of connections, manifest sections, Plans and restore points
//! (#48). Generated to TypeScript like the rest (see
//! [`plan_typescript_files`]).

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// `(file name, TypeScript source)` for every type here.
pub fn plan_typescript_files() -> Vec<(String, String)> {
    let cfg = ts_rs::Config::new();
    macro_rules! files {
        ($($t:ty),* $(,)?) => {
            vec![$((
                format!("{}.ts", <$t as TS>::name(&cfg)),
                <$t as TS>::export_to_string(&cfg).expect("exportable"),
            )),*]
        };
    }
    files![
        crate::connections::ConnectionDto,
        crate::connections::ConnectionInput,
        SourceInput,
        SourceDto,
        TargetDto,
        ManifestSections,
    ]
}

/// A `[sources.<name>]` section to write.
#[derive(Debug, Clone, Deserialize, TS)]
pub struct SourceInput {
    pub name: String,
    /// `ddl`, `database`, `django` or `ef`.
    pub kind: String,
    pub dialect: String,
    pub path: Option<String>,
    /// The name of a saved connection (never a URL).
    pub connection: Option<String>,
    pub include: Vec<String>,
    pub exclude: Vec<String>,
}

#[derive(Debug, Clone, Serialize, TS)]
pub struct SourceDto {
    pub name: String,
    pub kind: String,
    pub dialect: String,
    pub path: Option<String>,
    pub connection: Option<String>,
    pub include: Vec<String>,
    pub exclude: Vec<String>,
}

/// A `[targets.<name>]` section: its keys as TOML text.
#[derive(Debug, Clone, Serialize, TS)]
pub struct TargetDto {
    pub name: String,
    pub toml: String,
}

#[derive(Debug, Clone, Serialize, TS)]
pub struct ManifestSections {
    pub sources: Vec<SourceDto>,
    pub targets: Vec<TargetDto>,
}

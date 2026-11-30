//! The published JSON Schema of the Project manifest, generated from the
//! Rust model types so the two can never drift apart.
//!
//! The newest Format version is generated live. When a Format version is
//! superseded, its schema is frozen by checking the generated file into
//! `schema/` and listing it in [`FROZEN`], so `kpdb schema --version N` keeps
//! answering for old versions. The checked-in `schema/format-vN.schema.json`
//! of the current version is compared with the generated one by a test, which
//! is how CI notices a stale file.

use serde_json::Value;

use crate::model::Manifest;
use crate::project::CURRENT_FORMAT_VERSION;

/// Schemas of superseded Format versions: (version, schema text).
const FROZEN: &[(u32, &str)] = &[];

fn generate() -> Value {
    let mut schema = serde_json::to_value(schemars::schema_for!(Manifest)).expect("serialisable");
    schema["title"] =
        format!("KpDbPlanner Project manifest (format_version {CURRENT_FORMAT_VERSION})").into();
    schema
}

/// The current schema as published: pretty JSON, one trailing newline.
pub fn generate_pretty() -> String {
    let mut s = serde_json::to_string_pretty(&generate()).expect("serialisable");
    s.push('\n');
    s
}

/// The JSON Schema for `version`, or `None` when no such version exists.
pub fn schema_for(version: u32) -> Option<Value> {
    if version == CURRENT_FORMAT_VERSION {
        return Some(generate());
    }
    FROZEN
        .iter()
        .find(|(v, _)| *v == version)
        .and_then(|(_, text)| serde_json::from_str(text).ok())
}

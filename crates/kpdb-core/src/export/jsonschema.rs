//! Export a Project as draft 2020-12 JSON Schema.

use serde_json::{json, Map, Value};

use crate::model::{Field, Table};
use crate::Project;

/// One generated file: path relative to the output folder, and its text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportFile {
    pub path: String,
    pub content: String,
}

const DIALECT_URI: &str = "https://json-schema.org/draft/2020-12/schema";

/// Export `project` as a single schema file.
pub fn export(project: &Project) -> Vec<ExportFile> {
    let m = &project.manifest;
    let mut root = Map::new();
    root.insert("$schema".into(), json!(DIALECT_URI));
    if let Some(name) = &m.name {
        root.insert("title".into(), json!(name));
    }
    let mut defs = Map::new();
    for (id, t) in &m.tables {
        defs.insert(id.clone(), table_schema(t));
    }
    root.insert("$defs".into(), Value::Object(defs));
    vec![ExportFile {
        path: "schema.json".into(),
        content: render(&Value::Object(root)),
    }]
}

fn render(v: &Value) -> String {
    let mut s = serde_json::to_string_pretty(v).expect("serialisable");
    s.push('\n');
    s
}

fn put_str(o: &mut Map<String, Value>, key: &str, v: &Option<String>) {
    if let Some(v) = v {
        o.insert(key.into(), json!(v));
    }
}

fn table_schema(t: &Table) -> Value {
    let mut o = Map::new();
    o.insert("type".into(), json!("object"));
    put_str(&mut o, "title", &t.display_name);
    put_str(&mut o, "description", &t.comment);
    let mut props = Map::new();
    let mut required = Vec::new();
    for (id, f) in &t.fields {
        props.insert(id.clone(), field_schema(f));
        if !f.nullable {
            required.push(json!(id));
        }
    }
    o.insert("properties".into(), Value::Object(props));
    if !required.is_empty() {
        o.insert("required".into(), Value::Array(required));
    }
    o.insert("additionalProperties".into(), json!(false));
    if !t.primary_key.is_empty() {
        o.insert("x-kpdb-primary-key".into(), json!(t.primary_key));
    }
    Value::Object(o)
}

fn field_schema(f: &Field) -> Value {
    let mut o = Map::new();
    o.insert("type".into(), json!(f.ty));
    put_str(&mut o, "title", &f.display_name);
    if let Some(l) = f.length {
        o.insert("maxLength".into(), json!(l));
    }
    put_str(&mut o, "description", &f.comment);
    Value::Object(o)
}

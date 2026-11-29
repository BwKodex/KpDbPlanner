//! Export a Project as draft 2020-12 JSON Schema.

use serde_json::{json, Map, Value};

use indexmap::IndexMap;

use crate::model::{Enum, Field, Literal, Table};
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
        defs.insert(id.clone(), table_schema(t, &m.enums));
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

/// Insert `key` as an object of `items` keyed by Id; nothing when empty.
fn put_map<T>(
    o: &mut Map<String, Value>,
    key: &str,
    items: &IndexMap<String, T>,
    to_json: impl Fn(&T) -> Map<String, Value>,
) {
    if items.is_empty() {
        return;
    }
    let m: Map<String, Value> = items
        .iter()
        .map(|(id, v)| (id.clone(), Value::Object(to_json(v))))
        .collect();
    o.insert(key.into(), Value::Object(m));
}

fn literal(l: &Literal) -> Value {
    match l {
        Literal::Str(s) => json!(s),
        Literal::Bool(b) => json!(b),
        Literal::Int(i) => json!(i),
        Literal::Float(f) => json!(f),
    }
}

fn table_schema(t: &Table, enums: &IndexMap<String, Enum>) -> Value {
    let mut o = Map::new();
    o.insert("type".into(), json!("object"));
    put_str(&mut o, "title", &t.display_name);
    put_str(&mut o, "description", &t.comment);
    let mut props = Map::new();
    let mut required = Vec::new();
    for (id, f) in &t.fields {
        props.insert(id.clone(), field_schema(f, enums));
        if !f.nullable {
            required.push(json!(id));
        }
    }
    o.insert("properties".into(), Value::Object(props));
    if !required.is_empty() {
        o.insert("required".into(), Value::Array(required));
    }
    o.insert("additionalProperties".into(), json!(false));
    put_str(&mut o, "x-kpdb-db-name", &t.db_name);
    if !t.primary_key.is_empty() {
        o.insert("x-kpdb-primary-key".into(), json!(t.primary_key));
    }
    put_map(&mut o, "x-kpdb-unique", &t.unique, |u| {
        let mut m = Map::new();
        m.insert("fields".into(), json!(u.fields));
        put_str(&mut m, "db_name", &u.db_name);
        m
    });
    put_map(&mut o, "x-kpdb-indexes", &t.indexes, |ix| {
        let mut m = Map::new();
        m.insert("fields".into(), json!(ix.fields));
        m.insert("unique".into(), json!(ix.unique));
        put_str(&mut m, "db_name", &ix.db_name);
        m
    });
    put_map(&mut o, "x-kpdb-checks", &t.checks, |c| {
        let mut m = Map::new();
        m.insert("expression".into(), json!(c.expression));
        put_str(&mut m, "db_name", &c.db_name);
        m
    });
    put_map(&mut o, "x-kpdb-foreign-keys", &t.foreign_keys, |k| {
        let mut m = Map::new();
        m.insert("fields".into(), json!(k.fields));
        m.insert("references".into(), json!(k.references));
        if !k.references_fields.is_empty() {
            m.insert("references_fields".into(), json!(k.references_fields));
        }
        put_str(&mut m, "on_delete", &k.on_delete);
        put_str(&mut m, "on_update", &k.on_update);
        put_str(&mut m, "db_name", &k.db_name);
        m
    });
    Value::Object(o)
}

fn field_schema(f: &Field, enums: &IndexMap<String, Enum>) -> Value {
    let mut o = Map::new();
    let mut ty = Some(match f.ty.as_str() {
        "boolean" => "boolean",
        "integer" => "integer",
        "decimal" | "float" => "number",
        "json" => "",
        _ => "string",
    });
    if ty == Some("") {
        ty = None;
    }
    let mut extra = Map::new();
    match f.ty.as_str() {
        "integer" => integer_bounds(f, &mut extra),
        "decimal" => {
            if let Some(p) = f.precision {
                extra.insert("x-kpdb-precision".into(), json!(p));
            }
            if let Some(s) = f.scale {
                extra.insert("x-kpdb-scale".into(), json!(s));
            }
        }
        "string" => {
            if let Some(l) = f.length {
                extra.insert("maxLength".into(), json!(l));
            }
        }
        "binary" => {
            extra.insert("contentEncoding".into(), json!("base64"));
        }
        "date" => {
            extra.insert("format".into(), json!("date"));
        }
        "time" => {
            extra.insert("format".into(), json!("time"));
        }
        "datetime" => {
            extra.insert("format".into(), json!("date-time"));
            if let Some(tz) = f.timezone {
                extra.insert("x-kpdb-timezone".into(), json!(tz));
            }
        }
        "uuid" => {
            extra.insert("format".into(), json!("uuid"));
        }
        _ => {}
    }
    if let Some(ty) = ty {
        if f.nullable {
            o.insert("type".into(), json!([ty, "null"]));
        } else {
            o.insert("type".into(), json!(ty));
        }
    }
    // Keywords that constrain the value come before annotations.
    let (constraints, annotations): (Vec<_>, Vec<_>) = extra
        .into_iter()
        .partition(|(k, _)| !k.starts_with("x-kpdb-"));
    o.extend(constraints);
    if let (true, Some(e)) = (f.ty == "enum", f.enum_ref.as_ref()) {
        if let Some(en) = enums.get(e) {
            let mut values: Vec<Value> = en
                .values
                .iter()
                .map(|(k, v)| json!(v.value.as_deref().unwrap_or(k)))
                .collect();
            if f.nullable {
                values.push(Value::Null);
            }
            o.insert("enum".into(), Value::Array(values));
        }
        o.insert("x-kpdb-enum".into(), json!(e));
    }
    put_str(&mut o, "title", &f.display_name);
    put_str(&mut o, "description", &f.comment);
    if let Some(v) = f.default.as_ref().and_then(|d| d.value.as_ref()) {
        o.insert("default".into(), literal(v));
    }
    o.extend(annotations);
    put_str(&mut o, "x-kpdb-db-name", &f.db_name);
    if f.identity {
        o.insert("x-kpdb-identity".into(), json!(true));
    }
    if let Some(d) = &f.default {
        if let Some(e) = &d.expression {
            o.insert("x-kpdb-default".into(), json!({ "expression": e }));
        } else if let Some(s) = &d.sequence {
            o.insert("x-kpdb-default".into(), json!({ "sequence": s }));
        }
    }
    if !f.native.is_empty() {
        o.insert("x-kpdb-native".into(), json!(f.native));
    }
    Value::Object(o)
}

/// `minimum`/`maximum` from `bits` and `unsigned`; unbounded without `bits`.
fn integer_bounds(f: &Field, o: &mut Map<String, Value>) {
    let unsigned = f.unsigned == Some(true);
    match f.bits {
        Some(b @ 1..=64) if unsigned => {
            o.insert("minimum".into(), json!(0));
            o.insert("maximum".into(), json!(u64::MAX >> (64 - b)));
        }
        Some(b @ 1..=64) => {
            o.insert("minimum".into(), json!(i64::MIN >> (64 - b)));
            o.insert("maximum".into(), json!(i64::MAX >> (64 - b)));
        }
        _ if unsigned => {
            o.insert("minimum".into(), json!(0));
        }
        _ => {}
    }
}

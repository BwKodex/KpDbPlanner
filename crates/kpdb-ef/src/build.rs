//! From parsed classes to a [`SourceModel`]: which classes are entities,
//! what the attributes and the fluent configuration say about them.

use std::collections::{BTreeMap, BTreeSet};

use indexmap::IndexMap;
use kpdb_core::import::model::*;
use kpdb_core::import::ReadResult;
use kpdb_core::{Diagnostic, Severity};

use crate::syntax::{self, Class, Prop, TypeRef};
use crate::{codes, CsFile, EfRead, Marked};

struct Cx {
    diagnostics: Vec<Diagnostic>,
}

impl Cx {
    fn warn(&mut self, code: &'static str, message: String, file: &str, line: u32, id: Option<&str>) {
        self.diagnostics.push(Diagnostic {
            severity: Severity::Warning,
            code,
            message,
            file: Some(file.to_string()),
            line: Some(line),
            id_path: id.map(String::from),
        });
    }
}

fn is_context(c: &Class, classes: &BTreeMap<String, Class>, depth: usize) -> bool {
    depth < 8
        && c.bases.iter().any(|b| {
            b.name == "DbContext"
                || b.name.ends_with("DbContext")
                || classes
                    .get(&b.name)
                    .is_some_and(|p| is_context(p, classes, depth + 1))
        })
}

/// C# type name to (Logical type, bits, timezone).
fn scalar(name: &str) -> Option<(&'static str, Option<u32>, Option<bool>)> {
    Some(match name {
        "bool" | "Boolean" => ("boolean", None, None),
        "byte" | "sbyte" => ("integer", Some(8), None),
        "short" | "ushort" | "Int16" | "UInt16" => ("integer", Some(16), None),
        "int" | "uint" | "Int32" | "UInt32" => ("integer", Some(32), None),
        "long" | "ulong" | "Int64" | "UInt64" => ("integer", Some(64), None),
        "decimal" | "Decimal" => ("decimal", None, None),
        "float" | "Single" => ("float", Some(32), None),
        "double" | "Double" => ("float", Some(64), None),
        "string" | "String" | "char" => ("string", None, None),
        "byte[]" => ("binary", None, None),
        "Guid" => ("uuid", None, None),
        "DateTime" => ("datetime", None, Some(false)),
        "DateTimeOffset" => ("datetime", None, Some(true)),
        "DateOnly" => ("date", None, None),
        "TimeOnly" | "TimeSpan" => ("time", None, None),
        "JsonDocument" | "JsonElement" => ("json", None, None),
        _ => return None,
    })
}

fn is_reference_type(ty: &str) -> bool {
    matches!(ty, "string" | "binary" | "json")
}

struct Ent {
    class: String,
    set_name: Option<String>,
}

pub fn build(files: &[CsFile]) -> EfRead {
    let mut cx = Cx {
        diagnostics: Vec::new(),
    };
    let mut classes: BTreeMap<String, Class> = BTreeMap::new();
    let mut enums: BTreeMap<String, syntax::EnumDecl> = BTreeMap::new();
    for f in files {
        let p = syntax::parse(&f.path, &f.text);
        if let Some(l) = p.error_line {
            cx.warn(
                codes::SYNTAX,
                "syntax errors in this C# file; what could be read is used".into(),
                &f.path,
                l,
                None,
            );
        }
        for c in p.classes {
            match classes.get_mut(&c.name) {
                Some(have) => {
                    have.bases.extend(c.bases);
                    have.attrs.extend(c.attrs);
                    have.comments.extend(c.comments);
                    have.props.extend(c.props);
                    have.methods.extend(c.methods);
                    have.nullable |= c.nullable;
                }
                None => {
                    classes.insert(c.name.clone(), c);
                }
            }
        }
        for e in p.enums {
            enums.insert(e.name.clone(), e);
        }
    }

    // Entity types: DbSet<T> of every context.
    let mut ents: Vec<Ent> = Vec::new();
    for c in classes.values() {
        if !is_context(c, &classes, 0) {
            continue;
        }
        for p in &c.props {
            if p.ty.name == "DbSet" && p.ty.args.len() == 1 {
                ents.push(Ent {
                    class: p.ty.args[0].name.clone(),
                    set_name: Some(p.name.clone()),
                });
            }
        }
    }

    let mut model = SourceModel::default();
    for e in &ents {
        let Some(c) = classes.get(&e.class) else {
            continue;
        };
        let table = e.set_name.clone().unwrap_or_else(|| c.name.clone());
        let t = table_of(c, &classes);
        model.objects.push(SourceObject {
            name: QualName::new(None, &table),
            comment: None,
            body: ObjectBody::Table(t),
        });
    }
    EfRead {
        read: ReadResult {
            model,
            diagnostics: cx.diagnostics,
        },
        marked: Vec::<Marked>::new(),
    }
}

fn table_of(c: &Class, _classes: &BTreeMap<String, Class>) -> SourceTable {
    let mut t = SourceTable::default();
    let mut pk: Vec<String> = Vec::new();
    for p in &c.props {
        if !p.public || p.is_static || !p.mappable {
            continue;
        }
        let Some(col) = column(p, c) else { continue };
        let lower = p.name.to_lowercase();
        if lower == "id" || lower == format!("{}id", c.name.to_lowercase()) {
            pk.push(p.name.clone());
        }
        t.columns.insert(p.name.clone(), col);
    }
    for k in &pk {
        let col = t.columns.get_mut(k).expect("pk column");
        col.nullable = false;
        if pk.len() == 1 && col.ty == "integer" {
            col.identity = true;
        }
    }
    t.primary_key = pk;
    t
}

fn column(p: &Prop, c: &Class) -> Option<SourceColumn> {
    let (ty, bits, tz) = scalar(&p.ty.name)?;
    let mut col = SourceColumn::new(ty);
    col.bits = bits;
    col.timezone = tz;
    col.nullable = p.ty.nullable || (is_reference_type(ty) && !c.nullable);
    Some(col)
}

#[allow(dead_code)]
fn _unused(_: &IndexMap<String, String>, _: &BTreeSet<String>, _: &TypeRef) {}

//! From parsed classes to a [`SourceModel`]: which classes are entities,
//! what the attributes and the fluent configuration say about them.

use std::collections::BTreeMap;

use kpdb_core::import::model::*;
use kpdb_core::import::ReadResult;
use kpdb_core::{Diagnostic, Severity};

use crate::syntax::{Attr, Class, Prop, Value};
use crate::{codes, syntax, CsFile, EfRead, Marked};

struct Cx {
    diagnostics: Vec<Diagnostic>,
}

impl Cx {
    fn warn(
        &mut self,
        code: &'static str,
        message: String,
        file: &str,
        line: u32,
        id: Option<&str>,
    ) {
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

/// What configuration says about one property.
#[derive(Default)]
struct PropCfg {
    column: Option<String>,
    native: Option<String>,
    max_len: Option<u32>,
    precision: Option<(u32, Option<u32>)>,
    required: Option<bool>,
    key: bool,
    ignored: bool,
    comment: Option<String>,
    generated: Option<Generated>,
}

#[derive(Clone, Copy, PartialEq)]
enum Generated {
    Never,
    OnAdd,
}

struct IdxCfg {
    name: Option<String>,
    props: Vec<String>,
    unique: bool,
}

struct EntCfg {
    class: String,
    set_name: Option<String>,
    table: Option<String>,
    schema: Option<String>,
    keyless: bool,
    pk: Option<Vec<String>>,
    comment: Option<String>,
    indexes: Vec<IdxCfg>,
    checks: Vec<SourceCheck>,
    props: BTreeMap<String, PropCfg>,
}

fn int(v: &Value) -> Option<u32> {
    match v {
        Value::Int(i) => u32::try_from(*i).ok(),
        _ => None,
    }
}

fn str_args(attr: &Attr) -> Vec<String> {
    attr.args
        .iter()
        .filter_map(|a| match a {
            Value::Str(s) | Value::Ident(s) => Some(s.clone()),
            _ => None,
        })
        .collect()
}

impl EntCfg {
    fn new(class: &str, set_name: Option<String>) -> Self {
        EntCfg {
            class: class.to_string(),
            set_name,
            table: None,
            schema: None,
            keyless: false,
            pk: None,
            comment: None,
            indexes: Vec::new(),
            checks: Vec::new(),
            props: BTreeMap::new(),
        }
    }

    fn prop(&mut self, name: &str) -> &mut PropCfg {
        self.props.entry(name.to_string()).or_default()
    }

    /// Data annotations of the class and its properties.
    fn read_attributes(&mut self, c: &Class) {
        for a in &c.attrs {
            match a.name.as_str() {
                "Table" => {
                    self.table = a.args.first().and_then(Value::as_str).map(String::from);
                    if let Some(Value::Str(s)) = a.named("Schema") {
                        self.schema = Some(s.clone());
                    }
                }
                "Keyless" => self.keyless = true,
                "Comment" => {
                    self.comment = a.args.first().and_then(Value::as_str).map(String::from)
                }
                "PrimaryKey" => self.pk = Some(str_args(a)),
                "Index" => self.indexes.push(IdxCfg {
                    props: str_args(a),
                    unique: matches!(a.named("IsUnique"), Some(Value::Bool(true))),
                    name: match a.named("Name") {
                        Some(Value::Str(s)) => Some(s.clone()),
                        _ => None,
                    },
                }),
                "CheckConstraint" => {
                    if let (Some(Value::Str(n)), Some(Value::Str(e))) = (a.args.first(), a.args.get(1))
                    {
                        self.checks.push(SourceCheck {
                            name: Some(n.clone()),
                            expression: e.clone(),
                        });
                    }
                }
                _ => {}
            }
        }
        for p in &c.props {
            let cfg = self.prop(&p.name);
            for a in &p.attrs {
                match a.name.as_str() {
                    "Key" => cfg.key = true,
                    "NotMapped" => cfg.ignored = true,
                    "Required" => cfg.required = Some(true),
                    "MaxLength" | "StringLength" => cfg.max_len = a.args.first().and_then(int),
                    "Column" => {
                        if let Some(Value::Str(s)) = a.args.first() {
                            cfg.column = Some(s.clone());
                        }
                        if let Some(Value::Str(s)) = a.named("TypeName") {
                            cfg.native = Some(s.clone());
                        }
                    }
                    "Precision" => {
                        cfg.precision = a.args.first().and_then(int).map(|p| (p, a.args.get(1).and_then(int)))
                    }
                    "Comment" => cfg.comment = a.args.first().and_then(Value::as_str).map(String::from),
                    "DatabaseGenerated" => {
                        if let Some(Value::Ident(o)) = a.args.first() {
                            cfg.generated = match o.rsplit('.').next() {
                                Some("None") => Some(Generated::Never),
                                Some("Identity") => Some(Generated::OnAdd),
                                _ => None,
                            };
                        }
                    }
                    _ => {}
                }
            }
        }
    }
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
    let mut ents: Vec<EntCfg> = Vec::new();
    for c in classes.values() {
        if !is_context(c, &classes, 0) {
            continue;
        }
        for p in &c.props {
            if p.ty.name == "DbSet" && p.ty.args.len() == 1 {
                ents.push(EntCfg::new(&p.ty.args[0].name, Some(p.name.clone())));
            }
        }
    }
    for e in &mut ents {
        if let Some(c) = classes.get(&e.class) {
            e.read_attributes(c);
        }
    }

    let mut model = SourceModel::default();
    for e in &ents {
        let Some(c) = classes.get(&e.class) else {
            continue;
        };
        let name = e
            .table
            .clone()
            .or_else(|| e.set_name.clone())
            .unwrap_or_else(|| c.name.clone());
        model.objects.push(SourceObject {
            name: QualName {
                schema: e.schema.clone(),
                name,
            },
            comment: e.comment.clone(),
            body: ObjectBody::Table(table_of(e, c)),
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

fn column_name(e: &EntCfg, p: &Prop) -> String {
    e.props
        .get(&p.name)
        .and_then(|c| c.column.clone())
        .unwrap_or_else(|| p.name.clone())
}

fn table_of(e: &EntCfg, c: &Class) -> SourceTable {
    let mut t = SourceTable::default();
    let mut names: BTreeMap<&str, String> = BTreeMap::new();
    let mut keyed: Vec<&str> = Vec::new();
    let empty = PropCfg::default();
    for p in &c.props {
        let cfg = e.props.get(&p.name).unwrap_or(&empty);
        if !p.public || p.is_static || !p.mappable || cfg.ignored {
            continue;
        }
        let Some(col) = column(p, c, cfg) else {
            continue;
        };
        let cname = column_name(e, p);
        let lower = p.name.to_lowercase();
        if cfg.key || (lower == "id" || lower == format!("{}id", c.name.to_lowercase())) {
            keyed.push(&p.name);
        }
        names.insert(&p.name, cname.clone());
        t.columns.insert(cname, col);
    }
    let pk: Vec<&str> = match &e.pk {
        Some(p) => p.iter().map(String::as_str).collect(),
        None if e.keyless => vec![],
        None => {
            let explicit: Vec<&str> = keyed
                .iter()
                .copied()
                .filter(|k| e.props.get(*k).is_some_and(|c| c.key))
                .collect();
            if explicit.is_empty() {
                keyed.iter().take(1).copied().collect()
            } else {
                explicit
            }
        }
    };
    t.primary_key = pk.iter().filter_map(|p| names.get(p).cloned()).collect();
    for k in &t.primary_key {
        let prop = names.iter().find(|(_, c)| *c == k).map(|(p, _)| *p);
        let generated = prop.and_then(|p| e.props.get(p)).and_then(|c| c.generated);
        let col = t.columns.get_mut(k).expect("pk column");
        col.nullable = false;
        if pk.len() == 1 && col.ty == "integer" && generated != Some(Generated::Never) {
            col.identity = true;
        }
    }
    for i in &e.indexes {
        t.indexes.push(SourceIndex {
            name: i.name.clone(),
            columns: i.props.iter().filter_map(|p| names.get(p.as_str()).cloned()).collect(),
            unique: i.unique,
        });
    }
    t.checks.extend(e.checks.iter().cloned());
    t
}

fn column(p: &Prop, c: &Class, cfg: &PropCfg) -> Option<SourceColumn> {
    let (ty, bits, tz) = scalar(&p.ty.name)?;
    let mut col = SourceColumn::new(ty);
    col.bits = bits;
    col.timezone = tz;
    col.nullable = p.ty.nullable || (is_reference_type(ty) && !c.nullable);
    if cfg.required == Some(true) {
        col.nullable = false;
    }
    if matches!(ty, "string" | "binary") {
        col.length = cfg.max_len;
    }
    if ty == "decimal" {
        if let Some((pr, sc)) = cfg.precision {
            col.precision = Some(pr);
            col.scale = sc;
        }
    }
    col.native = cfg.native.clone();
    col.comment = cfg.comment.clone();
    Some(col)
}

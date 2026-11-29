//! From parsed classes to a [`SourceModel`]: which classes are entities,
//! what the attributes and the fluent configuration say about them.

use std::collections::{BTreeMap, BTreeSet};

use kpdb_core::import::model::*;
use kpdb_core::import::ReadResult;
use kpdb_core::{Diagnostic, Severity};

use crate::syntax::{Attr, Class, Prop, TypeRef, Value};
use crate::{codes, syntax, CsFile, EfRead, Marked, MarkedField, MarkedKey};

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
    default: Option<SourceDefault>,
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
    rels: Vec<RelCfg>,
    /// `ToView("name")`
    view: Option<String>,
    /// Configuration this import cannot read: the entity is left unmapped.
    skip: Option<(&'static str, String, u32)>,
    /// Properties configured as owned or complex types.
    owned: Vec<(String, u32)>,
    /// The Id a `// kpdb:<id>` marker on the class names.
    marker: Option<String>,
}

/// The `kpdb:` marker of a run of comments, if any: its text after `kpdb:`.
fn marker_of(comments: &[String]) -> Option<String> {
    comments.iter().rev().find_map(|c| {
        let t = c.trim_start_matches('/').trim();
        let rest = t.strip_prefix("kpdb:")?;
        rest.split_whitespace().next().map(String::from)
    })
}

/// The marker's field part when it reads `<table>.<field>` for `table`.
fn member_marker(comments: &[String], table: Option<&str>) -> Option<String> {
    let m = marker_of(comments)?;
    let (t, f) = m.split_once('.')?;
    (Some(t) == table && !f.contains(['.', '#'])).then(|| f.to_string())
}

/// `HasOne(..)` / `HasMany(..)` and what follows it.
#[derive(Default)]
struct RelCfg {
    many: bool,
    nav: Option<String>,
    /// `HasOne<T>()`
    target: Option<String>,
    inverse: Option<String>,
    many_to_many: bool,
    fk: Vec<String>,
    /// `HasForeignKey<T>`: the dependent type.
    fk_type: Option<String>,
    principal: Vec<String>,
    name: Option<String>,
    on_delete: Option<String>,
    required: Option<bool>,
    line: u32,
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
            rels: Vec::new(),
            view: None,
            skip: None,
            owned: Vec::new(),
            marker: None,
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
                    if let (Some(Value::Str(n)), Some(Value::Str(e))) =
                        (a.args.first(), a.args.get(1))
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
                        cfg.precision = a
                            .args
                            .first()
                            .and_then(int)
                            .map(|p| (p, a.args.get(1).and_then(int)))
                    }
                    "Comment" => {
                        cfg.comment = a.args.first().and_then(Value::as_str).map(String::from)
                    }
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

type OwnProps = BTreeMap<String, (Vec<String>, Vec<Prop>)>;

/// The properties of a class including those of its base classes (base
/// properties first).
fn inherited(name: &str, own: &OwnProps, depth: usize) -> Vec<Prop> {
    let Some((bases, props)) = own.get(name) else {
        return vec![];
    };
    let mut out = Vec::new();
    if depth < 8 {
        for b in bases {
            out.extend(inherited(b, own, depth + 1));
        }
    }
    out.extend(props.iter().cloned());
    out
}

/// `T` of an `IEntityTypeConfiguration<T>` base.
fn config_target(c: &Class) -> Option<String> {
    c.bases
        .iter()
        .find(|b| b.name == "IEntityTypeConfiguration" && b.args.len() == 1)
        .map(|b| b.args[0].name.clone())
}

fn default_of(v: &Value) -> Option<SourceDefault> {
    Some(match v {
        Value::Str(s) => SourceDefault::Str { value: s.clone() },
        Value::Int(i) => SourceDefault::Int { value: *i },
        Value::Float(f) => SourceDefault::Float { value: *f },
        Value::Bool(b) => SourceDefault::Bool { value: *b },
        Value::Ident(i) if i.contains('.') => SourceDefault::Str {
            value: i.rsplit('.').next().unwrap_or(i).to_string(),
        },
        _ => return None,
    })
}

/// The properties a selector or a list of names says.
fn members(args: &[Value]) -> Vec<String> {
    match args.first() {
        Some(Value::Members(m)) => m.clone(),
        _ => args
            .iter()
            .map_while(|a| a.as_str().map(String::from))
            .collect(),
    }
}

enum Cursor {
    Entity,
    Prop(String),
    Index(usize),
    Rel(usize),
    Other,
}

struct St<'a> {
    classes: &'a BTreeMap<String, Class>,
    ents: Vec<EntCfg>,
    default_schema: Option<String>,
    applied: Vec<String>,
    sequences: Vec<(SourceObject, Vec<String>)>,
}

impl St<'_> {
    fn ensure(&mut self, class: &str, set_name: Option<String>) -> usize {
        if let Some(i) = self.ents.iter().position(|e| e.class == class) {
            if self.ents[i].set_name.is_none() {
                self.ents[i].set_name = set_name;
            }
            return i;
        }
        let mut e = EntCfg::new(class, set_name);
        if let Some(c) = self.classes.get(class) {
            e.read_attributes(c);
            e.marker = marker_of(&c.comments).filter(|m| !m.contains(['.', '#']));
        }
        self.ents.push(e);
        self.ents.len() - 1
    }

    /// A statement rooted at the `ModelBuilder` parameter.
    fn model_chain(&mut self, chain: &syntax::Chain) {
        let Some(first) = chain.links.first() else {
            return;
        };
        match first.name.as_str() {
            "HasDefaultSchema" => {
                if let Some(Value::Str(s)) = first.args.first() {
                    self.default_schema = Some(s.clone());
                }
            }
            "HasSequence" => {
                let Some(name) = first.args.first().and_then(Value::as_str) else {
                    return;
                };
                let schema = first.args.get(1).and_then(Value::as_str);
                let (mut start, mut increment, mut min_value, mut max_value, mut cycle) =
                    (None, None, None, None, None);
                for l in &chain.links[1..] {
                    let n = match l.args.first() {
                        Some(Value::Int(i)) => Some(*i),
                        _ => None,
                    };
                    match l.name.as_str() {
                        "StartsAt" => start = n,
                        "IncrementsBy" => increment = n,
                        "HasMin" => min_value = n,
                        "HasMax" => max_value = n,
                        "IsCyclic" => {
                            cycle = Some(!matches!(l.args.first(), Some(Value::Bool(false))))
                        }
                        _ => {}
                    }
                }
                self.sequences.push((
                    SourceObject {
                        name: QualName::new(schema, name),
                        comment: None,
                        body: ObjectBody::Sequence {
                            start,
                            increment,
                            min_value,
                            max_value,
                            cycle,
                        },
                    },
                    chain.comments.clone(),
                ));
            }
            "Entity" => {
                let Some(t) = first.generic.first() else {
                    return;
                };
                let i = self.ensure(&t.name, None);
                if let Some(Value::Lambda { param, stmts }) = first.args.first() {
                    for s in stmts.iter().filter(|s| s.root.as_deref() == Some(param)) {
                        self.apply(i, &s.links);
                    }
                }
                self.apply(i, &chain.links[1..]);
            }
            "ApplyConfiguration" => {
                if let Some(Value::New(n)) = first.args.first() {
                    let n = n.clone();
                    self.apply_config(&n);
                }
            }
            _ => {}
        }
    }

    fn apply_config(&mut self, class: &str) {
        if self.applied.iter().any(|a| a == class) {
            return;
        }
        self.applied.push(class.to_string());
        let classes = self.classes;
        let Some(c) = classes.get(class) else { return };
        let Some(target) = config_target(c) else {
            return;
        };
        let i = self.ensure(&target, None);
        for m in c.methods.iter().filter(|m| m.name == "Configure") {
            let Some((_, param)) = m.params.first() else {
                continue;
            };
            for s in m.body.iter().filter(|s| s.root.as_deref() == Some(param)) {
                self.apply(i, &s.links);
            }
        }
    }

    /// The calls of one fluent chain on entity `i`.
    fn apply(&mut self, i: usize, links: &[syntax::Link]) {
        let mut cur = Cursor::Entity;
        for l in links {
            let a = &l.args;
            match l.name.as_str() {
                "ToTable" => {
                    let strs: Vec<&str> = a.iter().map_while(Value::as_str).collect();
                    let e = &mut self.ents[i];
                    if let Some(n) = strs.first() {
                        e.table = Some(n.to_string());
                    }
                    if let Some(s) = strs.get(1) {
                        e.schema = Some(s.to_string());
                    }
                    for v in a {
                        if let Value::Lambda { stmts, .. } = v {
                            for s in stmts {
                                self.apply(i, &s.links);
                            }
                        }
                    }
                    cur = Cursor::Entity;
                }
                "HasKey" => {
                    self.ents[i].pk = Some(members(a));
                    cur = Cursor::Entity;
                }
                "HasNoKey" => {
                    self.ents[i].keyless = true;
                    cur = Cursor::Entity;
                }
                "HasCheckConstraint" => {
                    if let (Some(Value::Str(n)), Some(Value::Str(x))) = (a.first(), a.get(1)) {
                        self.ents[i].checks.push(SourceCheck {
                            name: Some(n.clone()),
                            expression: x.clone(),
                        });
                    }
                    cur = Cursor::Entity;
                }
                "HasIndex" => {
                    let (props, name) = match a.first() {
                        Some(Value::Members(m)) => (m.clone(), a.get(1).and_then(Value::as_str)),
                        _ => (members(a), None),
                    };
                    self.ents[i].indexes.push(IdxCfg {
                        name: name.map(String::from),
                        props,
                        unique: false,
                    });
                    cur = Cursor::Index(self.ents[i].indexes.len() - 1);
                }
                "Property" => {
                    let name = members(a).into_iter().next();
                    cur = match name {
                        Some(n) => Cursor::Prop(n),
                        None => Cursor::Other,
                    };
                }
                "ToView" => {
                    self.ents[i].view = a.first().and_then(Value::as_str).map(String::from);
                    if let Some(sc) = a.get(1).and_then(Value::as_str) {
                        self.ents[i].schema = Some(sc.to_string());
                    }
                    cur = Cursor::Entity;
                }
                "HasBaseType"
                | "HasDiscriminator"
                | "UseTphMappingStrategy"
                | "UseTptMappingStrategy"
                | "UseTpcMappingStrategy" => {
                    self.ents[i].skip.get_or_insert((
                        codes::INHERITANCE,
                        format!("uses inheritance (`{}`)", l.name),
                        l.line,
                    ));
                    cur = Cursor::Other;
                }
                "SplitToTable" => {
                    self.ents[i].skip.get_or_insert((
                        codes::TABLE_SPLITTING,
                        "uses table splitting (`SplitToTable`)".into(),
                        l.line,
                    ));
                    cur = Cursor::Other;
                }
                "ToSqlQuery" | "ToFunction" | "ToSql" => {
                    self.ents[i].skip.get_or_insert((
                        codes::UNSUPPORTED,
                        format!("is mapped with `{}`", l.name),
                        l.line,
                    ));
                    cur = Cursor::Other;
                }
                "OwnsOne" | "OwnsMany" | "ComplexProperty" | "ComplexCollection" => {
                    if let Some(n) = members(a).into_iter().next() {
                        self.ents[i].owned.push((n, l.line));
                    }
                    cur = Cursor::Other;
                }
                "HasOne" | "HasMany" => {
                    let many = l.name == "HasMany";
                    self.ents[i].rels.push(RelCfg {
                        many,
                        nav: members(a).into_iter().next(),
                        target: l.generic.first().map(|t| t.name.clone()),
                        line: l.line,
                        ..RelCfg::default()
                    });
                    cur = Cursor::Rel(self.ents[i].rels.len() - 1);
                }
                "HasComment" => {
                    let c = a.first().and_then(Value::as_str).map(String::from);
                    match &cur {
                        Cursor::Prop(p) => self.ents[i].prop(p).comment = c,
                        _ => self.ents[i].comment = c,
                    }
                }
                _ => match &cur {
                    Cursor::Prop(p) => {
                        let p = p.clone();
                        self.prop_call(i, &p, l);
                    }
                    Cursor::Rel(x) => {
                        let r = &mut self.ents[i].rels[*x];
                        match l.name.as_str() {
                            "WithOne" => r.inverse = members(a).into_iter().next(),
                            "WithMany" => {
                                r.inverse = members(a).into_iter().next();
                                r.many_to_many = r.many;
                            }
                            "HasForeignKey" => {
                                r.fk = members(a);
                                r.fk_type = l.generic.first().map(|t| t.name.clone());
                            }
                            "HasPrincipalKey" => r.principal = members(a),
                            "HasConstraintName" => {
                                r.name = a.first().and_then(Value::as_str).map(String::from)
                            }
                            "IsRequired" => {
                                r.required = Some(!matches!(a.first(), Some(Value::Bool(false))))
                            }
                            "OnDelete" => {
                                if let Some(Value::Ident(b)) = a.first() {
                                    r.on_delete =
                                        Some(b.rsplit('.').next().unwrap_or(b).to_string());
                                }
                            }
                            _ => {}
                        }
                    }
                    Cursor::Index(x) => {
                        let ix = &mut self.ents[i].indexes[*x];
                        match l.name.as_str() {
                            "IsUnique" => {
                                ix.unique = !matches!(a.first(), Some(Value::Bool(false)))
                            }
                            "HasDatabaseName" => {
                                ix.name = a.first().and_then(Value::as_str).map(String::from)
                            }
                            _ => {}
                        }
                    }
                    _ => {}
                },
            }
        }
    }

    fn prop_call(&mut self, i: usize, prop: &str, l: &syntax::Link) {
        let a = &l.args;
        let s = a.first().and_then(Value::as_str).map(String::from);
        let cfg = self.ents[i].prop(prop);
        match l.name.as_str() {
            "HasColumnName" => cfg.column = s,
            "HasColumnType" => cfg.native = s,
            "HasMaxLength" => cfg.max_len = a.first().and_then(int),
            "HasPrecision" => {
                cfg.precision = a.first().and_then(int).map(|p| (p, a.get(1).and_then(int)))
            }
            "IsRequired" => cfg.required = Some(!matches!(a.first(), Some(Value::Bool(false)))),
            "HasDefaultValue" => cfg.default = a.first().and_then(default_of),
            "HasDefaultValueSql" => cfg.default = s.map(|text| SourceDefault::Expression { text }),
            "ValueGeneratedNever" => cfg.generated = Some(Generated::Never),
            "ValueGeneratedOnAdd" => cfg.generated = Some(Generated::OnAdd),
            _ => {}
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

    // Properties of base classes outside the model count as the entity's own
    // (a mapped superclass); real inheritance is handled where entities are
    // known.
    let own: BTreeMap<String, (Vec<String>, Vec<Prop>)> = classes
        .iter()
        .map(|(n, c)| {
            (
                n.clone(),
                (
                    c.bases.iter().map(|b| b.name.clone()).collect(),
                    c.props.clone(),
                ),
            )
        })
        .collect();
    for (n, c) in classes.iter_mut() {
        c.props = inherited(n, &own, 0);
    }
    let mut st = St {
        classes: &classes,
        ents: Vec::new(),
        default_schema: None,
        applied: Vec::new(),
        sequences: Vec::new(),
    };
    // Entity types: DbSet<T> of every context.
    let contexts: Vec<&Class> = classes
        .values()
        .filter(|c| is_context(c, &classes, 0))
        .collect();
    for c in &contexts {
        for p in &c.props {
            if p.ty.name == "DbSet" && p.ty.args.len() == 1 {
                st.ensure(&p.ty.args[0].name, Some(p.name.clone()));
            }
        }
    }
    for c in &contexts {
        for m in c.methods.iter().filter(|m| m.name == "OnModelCreating") {
            let Some((_, param)) = m.params.first() else {
                continue;
            };
            for chain in m.body.iter().filter(|s| s.root.as_deref() == Some(param)) {
                st.model_chain(chain);
            }
        }
    }
    // Configuration classes not applied by name: all are, as
    // `ApplyConfigurationsFromAssembly` would.
    let configs: Vec<String> = classes
        .values()
        .filter(|c| config_target(c).is_some())
        .map(|c| c.name.clone())
        .collect();
    for name in configs {
        st.apply_config(&name);
    }
    let St {
        ents,
        default_schema,
        sequences,
        ..
    } = st;

    let ent_names: BTreeSet<String> = ents.iter().map(|e| e.class.clone()).collect();
    if ents.is_empty() {
        cx.diagnostics.push(Diagnostic {
            severity: Severity::Warning,
            code: codes::NO_ENTITIES,
            message: "no entity types found (no `DbSet<T>` property, `Entity<T>()` call or `IEntityTypeConfiguration<T>` class)".into(),
            file: None,
            line: None,
            id_path: None,
        });
    }
    let skips = unmapped_entities(&ents, &classes, &ent_names, default_schema.as_deref());
    let mut built: Vec<Built> = Vec::new();
    let mut unmapped: Vec<QualName> = Vec::new();
    let mut used_enums: BTreeSet<String> = BTreeSet::new();
    for mut e in ents {
        let Some(c) = classes.get(&e.class) else {
            continue;
        };
        if let Some((code, why, line)) = skips.get(&e.class) {
            cx.warn(
                code,
                format!("entity `{}` {why}; left unmapped and not imported", e.class),
                &c.file,
                *line,
                None,
            );
            let name = e
                .view
                .clone()
                .or_else(|| e.table.clone())
                .or_else(|| e.set_name.clone())
                .unwrap_or_else(|| c.name.clone());
            unmapped.push(QualName {
                schema: e.schema.clone().or_else(|| default_schema.clone()),
                name,
            });
            continue;
        }
        if e.schema.is_none() {
            e.schema = default_schema.clone();
        }
        let (table, names) = table_of(
            &e,
            c,
            &ent_names,
            &enums,
            &mut used_enums,
            &classes,
            &mut cx,
        );
        let name = e
            .view
            .clone()
            .or_else(|| e.table.clone())
            .or_else(|| e.set_name.clone())
            .unwrap_or_else(|| c.name.clone());
        built.push(Built {
            qual: QualName {
                schema: e.schema.clone(),
                name,
            },
            comment: e.comment.clone(),
            table,
            names,
            cfg: e,
        });
    }
    let keys = resolve_foreign_keys(&mut built, &classes, &ent_names, &mut cx);
    let mut marked: Vec<Marked> = Vec::new();
    let mut fields: Vec<MarkedField> = Vec::new();
    for b in &built {
        let Some(id) = &b.cfg.marker else { continue };
        marked.push(Marked {
            id: id.clone(),
            name: b.qual.clone(),
            kind: if b.cfg.view.is_some() {
                "view"
            } else {
                "table"
            },
        });
        for p in &classes[&b.cfg.class].props {
            let (Some(col), Some(f)) = (b.names.get(&p.name), member_marker(&p.comments, Some(id)))
            else {
                continue;
            };
            fields.push(MarkedField {
                table: b.qual.clone(),
                column: col.clone(),
                id: f,
            });
        }
    }
    let mut model = SourceModel::default();
    for b in built {
        let body = if b.cfg.view.is_some() {
            ObjectBody::View(SourceView::default())
        } else {
            ObjectBody::Table(b.table)
        };
        model.objects.push(SourceObject {
            name: b.qual,
            comment: b.comment,
            body,
        });
    }
    for name in &used_enums {
        if let Some(id) = marker_of(&enums[name].comments).filter(|m| !m.contains(['.', '#'])) {
            marked.push(Marked {
                id,
                name: QualName::new(None, name),
                kind: "enum",
            });
        }
        model.objects.push(SourceObject {
            name: QualName::new(None, name),
            comment: None,
            body: ObjectBody::Enum {
                values: enums[name].members.clone(),
            },
        });
    }
    for (o, comments) in sequences {
        if let Some(id) = marker_of(&comments).filter(|m| !m.contains(['.', '#'])) {
            marked.push(Marked {
                id,
                name: o.name.clone(),
                kind: "sequence",
            });
        }
        model.objects.push(o);
    }
    EfRead {
        read: ReadResult {
            model,
            diagnostics: cx.diagnostics,
        },
        marked,
        fields,
        keys,
        unmapped,
    }
}

/// Entities the import leaves alone, with the code, the reason and a line.
fn unmapped_entities(
    ents: &[EntCfg],
    classes: &BTreeMap<String, Class>,
    ent_names: &BTreeSet<String>,
    default_schema: Option<&str>,
) -> BTreeMap<String, (&'static str, String, u32)> {
    let mut skips: BTreeMap<String, (&'static str, String, u32)> = BTreeMap::new();
    for e in ents {
        if let Some((code, why, line)) = &e.skip {
            skips.insert(e.class.clone(), (code, why.clone(), *line));
        }
        let Some(c) = classes.get(&e.class) else {
            continue;
        };
        for b in &c.bases {
            if b.name != e.class && ent_names.contains(&b.name) {
                skips.entry(e.class.clone()).or_insert((
                    codes::INHERITANCE,
                    format!("derives from `{}`", b.name),
                    c.line,
                ));
                let base_line = classes.get(&b.name).map_or(0, |x| x.line);
                skips.entry(b.name.clone()).or_insert((
                    codes::INHERITANCE,
                    format!("is the base type of `{}`", e.class),
                    base_line,
                ));
            }
        }
    }
    // Table splitting: two mapped entities on one table.
    let mut by_table: BTreeMap<(Option<String>, String), Vec<&EntCfg>> = BTreeMap::new();
    for e in ents.iter().filter(|e| !skips.contains_key(&e.class)) {
        let Some(c) = classes.get(&e.class) else {
            continue;
        };
        let name = e
            .view
            .clone()
            .or_else(|| e.table.clone())
            .or_else(|| e.set_name.clone())
            .unwrap_or_else(|| c.name.clone());
        let schema = e
            .schema
            .clone()
            .or_else(|| default_schema.map(String::from));
        by_table.entry((schema, name)).or_default().push(e);
    }
    for ((_, table), group) in by_table.iter().filter(|(_, g)| g.len() > 1) {
        for e in group {
            let others: Vec<&str> = group
                .iter()
                .filter(|o| o.class != e.class)
                .map(|o| o.class.as_str())
                .collect();
            let line = classes.get(&e.class).map_or(0, |c| c.line);
            skips.insert(
                e.class.clone(),
                (
                    codes::TABLE_SPLITTING,
                    format!(
                        "shares table `{table}` with `{}` (table splitting)",
                        others.join("`, `")
                    ),
                    line,
                ),
            );
        }
    }
    skips
}

/// An entity once its table is built.
struct Built {
    cfg: EntCfg,
    qual: QualName,
    comment: Option<String>,
    table: SourceTable,
    /// Property to column name.
    names: BTreeMap<String, String>,
}

/// The collection types a navigation can use, and their element type.
fn element_of(ty: &TypeRef) -> Option<&TypeRef> {
    const COLLECTIONS: [&str; 9] = [
        "ICollection",
        "List",
        "IList",
        "IEnumerable",
        "HashSet",
        "ISet",
        "Collection",
        "IReadOnlyCollection",
        "IReadOnlyList",
    ];
    (COLLECTIONS.contains(&ty.name.as_str()) && ty.args.len() == 1).then(|| &ty.args[0])
}

fn is_navigation(p: &Prop, ents: &BTreeSet<String>) -> bool {
    ents.contains(&p.ty.name) || element_of(&p.ty).is_some_and(|e| ents.contains(&e.name))
}

/// The key properties of an entity: configured, or by convention.
fn key_props(e: &EntCfg, c: &Class) -> Vec<String> {
    if let Some(p) = &e.pk {
        return p.clone();
    }
    if e.keyless {
        return vec![];
    }
    let mapped = |p: &&Prop| p.public && !p.is_static && p.mappable;
    let explicit: Vec<String> = c
        .props
        .iter()
        .filter(mapped)
        .filter(|p| e.props.get(&p.name).is_some_and(|c| c.key))
        .map(|p| p.name.clone())
        .collect();
    if !explicit.is_empty() {
        return explicit;
    }
    let by_name = format!("{}id", c.name.to_lowercase());
    c.props
        .iter()
        .filter(mapped)
        .find(|p| {
            let l = p.name.to_lowercase();
            l == "id" || l == by_name
        })
        .map(|p| vec![p.name.clone()])
        .unwrap_or_default()
}

fn column_name(e: &EntCfg, p: &Prop) -> String {
    e.props
        .get(&p.name)
        .and_then(|c| c.column.clone())
        .unwrap_or_else(|| p.name.clone())
}

fn table_of(
    e: &EntCfg,
    c: &Class,
    ents: &BTreeSet<String>,
    enums: &BTreeMap<String, syntax::EnumDecl>,
    used_enums: &mut BTreeSet<String>,
    classes: &BTreeMap<String, Class>,
    cx: &mut Cx,
) -> (SourceTable, BTreeMap<String, String>) {
    let mut t = SourceTable::default();
    let mut names: BTreeMap<String, String> = BTreeMap::new();
    let empty = PropCfg::default();
    for p in &c.props {
        let cfg = e.props.get(&p.name).unwrap_or(&empty);
        if !p.public || p.is_static || !p.mappable || cfg.ignored || is_navigation(p, ents) {
            continue;
        }
        let Some(col) = column(p, c, cfg, enums) else {
            let owned = e.owned.iter().any(|(n, _)| n == &p.name)
                || p.attrs.iter().any(|a| a.name == "ComplexType")
                || [&p.ty.name]
                    .into_iter()
                    .chain(element_of(&p.ty).map(|t| &t.name))
                    .any(|t| classes.contains_key(t) && !ents.contains(t));
            if owned {
                cx.warn(
                    codes::OWNED,
                    format!(
                        "property `{}.{}` is an owned or complex type; not imported",
                        c.name, p.name
                    ),
                    &c.file,
                    p.line,
                    None,
                );
            } else {
                cx.warn(
                    codes::UNMAPPED_TYPE,
                    format!(
                        "property `{}.{}` has type `{}`, which the model cannot express; not imported",
                        c.name, p.name, p.ty.display()
                    ),
                    &c.file,
                    p.line,
                    None,
                );
            }
            continue;
        };
        if col.ty == "enum" {
            used_enums.insert(p.ty.name.clone());
        }
        let cname = column_name(e, p);
        names.insert(p.name.clone(), cname.clone());
        t.columns.insert(cname, col);
    }
    let pk = key_props(e, c);
    t.primary_key = pk.iter().filter_map(|p| names.get(p).cloned()).collect();
    for p in &pk {
        let generated = e.props.get(p).and_then(|c| c.generated);
        let Some(col) = names.get(p).and_then(|n| t.columns.get_mut(n)) else {
            continue;
        };
        col.nullable = false;
        if pk.len() == 1 && col.ty == "integer" && generated != Some(Generated::Never) {
            col.identity = true;
        }
    }
    for i in &e.indexes {
        t.indexes.push(SourceIndex {
            name: i.name.clone(),
            columns: i
                .props
                .iter()
                .filter_map(|p| names.get(p.as_str()).cloned())
                .collect(),
            unique: i.unique,
        });
    }
    t.checks.extend(e.checks.iter().cloned());
    (t, names)
}

fn column(
    p: &Prop,
    c: &Class,
    cfg: &PropCfg,
    enums: &BTreeMap<String, syntax::EnumDecl>,
) -> Option<SourceColumn> {
    let (ty, bits, tz) = match scalar(&p.ty.name) {
        Some(s) => s,
        None if enums.contains_key(&p.ty.name) => ("enum", None, None),
        None => return None,
    };
    let mut col = SourceColumn::new(ty);
    if ty == "enum" {
        col.user_type = Some(QualName::new(None, &p.ty.name));
    }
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
    col.default = cfg.default.clone();
    col.native = cfg.native.clone();
    col.comment = cfg.comment.clone();
    Some(col)
}

/// A foreign key as the code says it, before columns are looked up.
struct FkDef {
    dependent: String,
    /// The navigation on the dependent that points at the principal.
    nav: Option<String>,
    principal: String,
    fk: Vec<String>,
    principal_props: Vec<String>,
    name: Option<String>,
    on_delete: Option<String>,
    required: Option<bool>,
    line: u32,
}

fn delete_action(behavior: &str) -> Option<&'static str> {
    Some(match behavior {
        "Cascade" | "ClientCascade" => "cascade",
        "Restrict" => "restrict",
        "SetNull" => "set_null",
        "NoAction" | "ClientSetNull" | "ClientNoAction" => "no_action",
        _ => return None,
    })
}

fn resolve_foreign_keys(
    built: &mut [Built],
    classes: &BTreeMap<String, Class>,
    ent_names: &BTreeSet<String>,
    cx: &mut Cx,
) -> Vec<MarkedKey> {
    let mut keys: Vec<MarkedKey> = Vec::new();
    let index: BTreeMap<String, usize> = built
        .iter()
        .enumerate()
        .map(|(i, b)| (b.cfg.class.clone(), i))
        .collect();
    let nav_target = |class: &str, nav: &str| -> Option<(String, bool)> {
        let p = classes.get(class)?.props.iter().find(|p| p.name == nav)?;
        match element_of(&p.ty) {
            Some(e) => Some((e.name.clone(), true)),
            None => Some((p.ty.name.clone(), false)),
        }
    };
    let mut m2m: BTreeSet<(String, String)> = BTreeSet::new();
    let mut defs: Vec<FkDef> = Vec::new();

    // Fluent relationships.
    for b in built.iter() {
        let e = &b.cfg;
        let loc = classes[&e.class].file.clone();
        for r in &e.rels {
            if r.many_to_many {
                let other = r
                    .nav
                    .as_deref()
                    .and_then(|n| nav_target(&e.class, n))
                    .map(|t| t.0)
                    .unwrap_or_else(|| "?".into());
                let pair = (
                    e.class.clone().min(other.clone()),
                    e.class.clone().max(other.clone()),
                );
                if m2m.insert(pair) {
                    cx.warn(
                        codes::UNSUPPORTED,
                        format!(
                            "many-to-many between `{}` and `{other}` (implicit join table) is not imported",
                            e.class
                        ),
                        &loc,
                        r.line,
                        None,
                    );
                }
                continue;
            }
            let target = r
                .nav
                .as_deref()
                .and_then(|n| nav_target(&e.class, n))
                .map(|t| t.0)
                .or_else(|| r.target.clone());
            let Some(target) = target else { continue };
            let key_on_target = r.many
                || r.fk_type
                    .as_deref()
                    .is_some_and(|t| t != e.class && t == target);
            let (dependent, principal, nav) = if key_on_target {
                (target, e.class.clone(), r.inverse.clone())
            } else {
                (e.class.clone(), target, r.nav.clone())
            };
            defs.push(FkDef {
                dependent,
                nav,
                principal,
                fk: r.fk.clone(),
                principal_props: r.principal.clone(),
                name: r.name.clone(),
                on_delete: r.on_delete.clone(),
                required: r.required,
                line: r.line,
            });
        }
    }

    // Navigations by attribute and convention.
    for b in built.iter() {
        let c = &classes[&b.cfg.class];
        for p in &c.props {
            let ref_target = ent_names.contains(&p.ty.name).then(|| p.ty.name.clone());
            let Some(principal) = ref_target else {
                if let Some(el) = element_of(&p.ty).filter(|e| ent_names.contains(&e.name)) {
                    // both sides collections: many-to-many
                    let back = classes.get(&el.name).is_some_and(|o| {
                        o.props
                            .iter()
                            .any(|q| element_of(&q.ty).is_some_and(|x| x.name == c.name))
                    });
                    let pair = (
                        c.name.clone().min(el.name.clone()),
                        c.name.clone().max(el.name.clone()),
                    );
                    if back && m2m.insert(pair) {
                        cx.warn(
                            codes::UNSUPPORTED,
                            format!(
                                "many-to-many between `{}` and `{}` (implicit join table) is not imported",
                                c.name, el.name
                            ),
                            &c.file,
                            p.line,
                            None,
                        );
                    }
                }
                continue;
            };
            if !p.public || p.is_static {
                continue;
            }
            if b.cfg.props.get(&p.name).is_some_and(|x| x.ignored) {
                continue;
            }
            let covered = defs
                .iter()
                .position(|d| d.dependent == c.name && d.nav.as_deref() == Some(&p.name));
            match covered {
                Some(_) => {}
                None => {
                    let mut fk = Vec::new();
                    for a in p.attrs.iter().filter(|a| a.name == "ForeignKey") {
                        if let Some(Value::Str(s)) = a.args.first() {
                            fk = s.split(',').map(|x| x.trim().to_string()).collect();
                        }
                    }
                    if fk.is_empty() {
                        // [ForeignKey("Nav")] on a key property
                        for q in &c.props {
                            for a in q.attrs.iter().filter(|a| a.name == "ForeignKey") {
                                if a.args.first().and_then(Value::as_str) == Some(p.name.as_str()) {
                                    fk.push(q.name.clone());
                                }
                            }
                        }
                    }
                    defs.push(FkDef {
                        dependent: c.name.clone(),
                        nav: Some(p.name.clone()),
                        principal,
                        fk,
                        principal_props: vec![],
                        name: None,
                        on_delete: None,
                        required: None,
                        line: p.line,
                    });
                }
            }
        }
    }

    // Look up the columns.
    for d in defs {
        let Some(&di) = index.get(&d.dependent) else {
            continue;
        };
        let Some(&pi) = index.get(&d.principal) else {
            cx.warn(
                codes::UNSUPPORTED,
                format!(
                    "foreign key from `{}` to `{}` is not imported: `{}` is unmapped",
                    d.dependent, d.principal, d.principal
                ),
                &classes[&d.dependent].file,
                d.line,
                None,
            );
            continue;
        };
        let file = classes[&d.dependent].file.clone();
        let mut fk = d.fk.clone();
        if fk.is_empty() {
            let pk = key_props(&built[pi].cfg, &classes[&d.principal]);
            let nav = d.nav.clone().unwrap_or_default();
            let mut cands = vec![format!("{nav}Id"), format!("{}Id", d.principal)];
            for k in &pk {
                cands.push(format!("{nav}{k}"));
                cands.push(format!("{}{k}", d.principal));
                cands.push(k.clone());
            }
            let own_key = key_props(&built[di].cfg, &classes[&d.dependent]);
            let found = cands.iter().find(|c| {
                built[di].names.contains_key(*c) && !(own_key.contains(c) && pk.contains(c))
            });
            match found {
                Some(f) => fk = vec![f.clone()],
                _ => {
                    cx.warn(
                        codes::SHADOW_KEY,
                        format!(
                            "navigation `{}.{nav}` to `{}` has no foreign key property (EF would add a shadow column); not imported",
                            d.dependent, d.principal
                        ),
                        &file,
                        d.line,
                        None,
                    );
                    continue;
                }
            }
        }
        let cols: Option<Vec<String>> =
            fk.iter().map(|p| built[di].names.get(p).cloned()).collect();
        let pcols: Option<Vec<String>> = d
            .principal_props
            .iter()
            .map(|p| built[pi].names.get(p).cloned())
            .collect();
        let (Some(cols), Some(pcols)) = (cols, pcols) else {
            cx.warn(
                codes::UNKNOWN_MEMBER,
                format!(
                    "foreign key of `{}` names a property `{}` or `{}` does not define; dropped",
                    d.dependent, d.dependent, d.principal
                ),
                &file,
                d.line,
                None,
            );
            continue;
        };
        let nullable = cols
            .iter()
            .any(|c| built[di].table.columns.get(c).is_some_and(|c| c.nullable));
        let required = d.required.unwrap_or(!nullable);
        let on_delete = d
            .on_delete
            .as_deref()
            .and_then(delete_action)
            .unwrap_or(if required { "cascade" } else { "no_action" });
        let references = built[pi].qual.clone();
        let hint = d.nav.as_deref().and_then(|n| {
            let p = classes[&d.dependent].props.iter().find(|p| p.name == n)?;
            member_marker(&p.comments, built[di].cfg.marker.as_deref())
        });
        if let Some(id) = hint {
            keys.push(MarkedKey {
                table: built[di].qual.clone(),
                columns: cols.clone(),
                id,
            });
        }
        built[di].table.foreign_keys.push(SourceForeignKey {
            name: d.name,
            columns: cols,
            references,
            references_columns: pcols,
            on_delete: Some(on_delete.to_string()),
            on_update: None,
        });
    }
    keys
}

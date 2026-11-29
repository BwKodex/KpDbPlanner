//! C# syntax tree (tree-sitter) to a small neutral description: classes,
//! properties, attributes, enums and the fluent call chains of
//! `OnModelCreating` / `Configure`. Nothing here knows EF; nothing is run.

use tree_sitter::{Node, Parser};

#[derive(Debug, Clone, Default)]
pub struct TypeRef {
    /// Last segment of the type name; `T[]` for arrays.
    pub name: String,
    pub nullable: bool,
    pub args: Vec<TypeRef>,
}

impl TypeRef {
    /// The type as written, e.g. `List<string>?`.
    pub fn display(&self) -> String {
        let mut out = self.name.clone();
        if !self.args.is_empty() {
            let a: Vec<String> = self.args.iter().map(TypeRef::display).collect();
            out.push_str(&format!("<{}>", a.join(", ")));
        }
        if self.nullable {
            out.push('?');
        }
        out
    }
}

#[derive(Debug, Clone)]
pub enum Value {
    Str(String),
    Int(i64),
    Float(f64),
    Bool(bool),
    Null,
    /// An identifier or member access, full text (`DeleteBehavior.Cascade`);
    /// `nameof(X)` yields `X`.
    Ident(String),
    /// A property selector: `e => e.A` or `e => new { e.A, e.B }`.
    Members(Vec<String>),
    /// A lambda with statements: its parameter name and the call chains.
    Lambda {
        param: String,
        stmts: Vec<Chain>,
    },
    New(String),
    Other(String),
}

impl Value {
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::Str(s) => Some(s),
            _ => None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Attr {
    pub name: String,
    /// Positional arguments.
    pub args: Vec<Value>,
    /// Named arguments (`IsUnique = true`).
    pub named: Vec<(String, Value)>,
    pub line: u32,
}

impl Attr {
    pub fn named(&self, n: &str) -> Option<&Value> {
        self.named.iter().find(|(k, _)| k == n).map(|(_, v)| v)
    }
}

#[derive(Debug, Clone)]
pub struct Link {
    pub name: String,
    pub generic: Vec<TypeRef>,
    pub args: Vec<Value>,
    pub line: u32,
}

/// `root.A(..).B(..)`: the root identifier and the calls in order.
#[derive(Debug, Clone)]
pub struct Chain {
    pub root: Option<String>,
    pub links: Vec<Link>,
    /// Comments directly before the statement.
    pub comments: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct Prop {
    pub name: String,
    pub ty: TypeRef,
    pub attrs: Vec<Attr>,
    pub comments: Vec<String>,
    pub line: u32,
    pub public: bool,
    pub is_static: bool,
    /// Mapped by EF's rules: an accessor pair or an auto-property.
    pub mappable: bool,
}

#[derive(Debug, Clone)]
pub struct Method {
    pub name: String,
    /// (type, parameter name)
    pub params: Vec<(TypeRef, String)>,
    pub body: Vec<Chain>,
}

#[derive(Debug, Clone, Default)]
pub struct Class {
    pub name: String,
    pub file: String,
    pub line: u32,
    pub nullable: bool,
    pub bases: Vec<TypeRef>,
    pub attrs: Vec<Attr>,
    pub comments: Vec<String>,
    pub props: Vec<Prop>,
    pub methods: Vec<Method>,
}

#[derive(Debug, Clone)]
pub struct EnumDecl {
    pub name: String,
    pub members: Vec<String>,
    pub comments: Vec<String>,
}

#[derive(Debug, Default)]
pub struct Parsed {
    pub classes: Vec<Class>,
    pub enums: Vec<EnumDecl>,
    /// Line of the first syntax error, if any.
    pub error_line: Option<u32>,
}

fn text<'a>(n: Node, src: &'a str) -> &'a str {
    &src[n.byte_range()]
}

fn line(n: Node) -> u32 {
    n.start_position().row as u32 + 1
}

pub fn type_ref(n: Node, src: &str) -> TypeRef {
    match n.kind() {
        "nullable_type" => {
            let inner = n
                .child_by_field_name("type")
                .or_else(|| n.named_child(0))
                .map(|c| type_ref(c, src))
                .unwrap_or_default();
            TypeRef {
                nullable: true,
                ..inner
            }
        }
        "qualified_name" | "alias_qualified_name" => n
            .child_by_field_name("name")
            .map(|c| type_ref(c, src))
            .unwrap_or_default(),
        "generic_name" => {
            let name = n
                .named_child(0)
                .map(|c| text(c, src).to_string())
                .unwrap_or_default();
            let mut args = Vec::new();
            let mut cur = n.walk();
            for c in n.named_children(&mut cur) {
                if c.kind() == "type_argument_list" {
                    let mut k = c.walk();
                    args.extend(c.named_children(&mut k).map(|a| type_ref(a, src)));
                }
            }
            if name == "Nullable" && args.len() == 1 {
                let mut t = args.remove(0);
                t.nullable = true;
                return t;
            }
            TypeRef {
                name,
                nullable: false,
                args,
            }
        }
        "array_type" => {
            let elem = n
                .child_by_field_name("type")
                .map(|c| type_ref(c, src))
                .unwrap_or_default();
            TypeRef {
                name: format!("{}[]", elem.name),
                nullable: false,
                args: vec![],
            }
        }
        _ => TypeRef {
            name: text(n, src).to_string(),
            nullable: false,
            args: vec![],
        },
    }
}

fn unescape(s: &str) -> String {
    let mut out = String::new();
    let mut it = s.chars();
    while let Some(c) = it.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match it.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('r') => out.push('\r'),
            Some('0') => out.push('\0'),
            Some(o) => out.push(o),
            None => {}
        }
    }
    out
}

fn last_segment(s: &str) -> String {
    s.rsplit('.').next().unwrap_or(s).trim().to_string()
}

fn lambda_param(n: Node, src: &str) -> String {
    let Some(p) = n.child_by_field_name("parameters") else {
        return String::new();
    };
    match p.kind() {
        "implicit_parameter" | "identifier" => text(p, src).to_string(),
        _ => {
            let mut c = p.walk();
            let first = p.named_children(&mut c).next();
            first
                .and_then(|f| f.child_by_field_name("name").or(Some(f)))
                .map(|f| text(f, src).to_string())
                .unwrap_or_default()
        }
    }
}

/// `e.A` with `e` the lambda parameter: the member `A`.
fn member_of(n: Node, param: &str, src: &str) -> Option<String> {
    if n.kind() != "member_access_expression" {
        return None;
    }
    let e = n.child_by_field_name("expression")?;
    if text(e, src) != param {
        return None;
    }
    Some(text(n.child_by_field_name("name")?, src).to_string())
}

pub fn value_of(n: Node, src: &str) -> Value {
    match n.kind() {
        "string_literal" | "verbatim_string_literal" | "raw_string_literal" => {
            let t = text(n, src);
            let inner = if let Some(v) = t.strip_prefix("@\"") {
                v.trim_end_matches('"').replace("\"\"", "\"")
            } else if t.starts_with("\"\"\"") {
                t.trim_matches('"').trim().to_string()
            } else {
                unescape(t.trim_start_matches('"').trim_end_matches('"'))
            };
            Value::Str(inner)
        }
        "integer_literal" => {
            let t = text(n, src).replace('_', "");
            let t = t.trim_end_matches(|c: char| "uUlL".contains(c));
            t.parse().map(Value::Int).unwrap_or(Value::Other(t.into()))
        }
        "real_literal" => {
            let t = text(n, src).replace('_', "");
            let t = t.trim_end_matches(|c: char| "fFdDmM".contains(c));
            if !t.contains(['.', 'e', 'E']) {
                // `0m`, `5f`: a whole number
                if let Ok(i) = t.parse::<i64>() {
                    return Value::Int(i);
                }
            }
            t.parse()
                .map(Value::Float)
                .unwrap_or(Value::Other(t.into()))
        }
        "boolean_literal" => Value::Bool(text(n, src) == "true"),
        "null_literal" => Value::Null,
        "prefix_unary_expression" if text(n, src).starts_with('-') => {
            match n.named_child(0).map(|c| value_of(c, src)) {
                Some(Value::Int(i)) => Value::Int(-i),
                Some(Value::Float(f)) => Value::Float(-f),
                _ => Value::Other(text(n, src).into()),
            }
        }
        "identifier" | "member_access_expression" => Value::Ident(text(n, src).to_string()),
        "invocation_expression" => {
            let f = n.child_by_field_name("function").map(|f| text(f, src));
            if f == Some("nameof") {
                let arg = n
                    .child_by_field_name("arguments")
                    .and_then(|a| a.named_child(0))
                    .map(|a| last_segment(text(a, src)));
                if let Some(a) = arg {
                    return Value::Ident(a);
                }
            }
            Value::Other(text(n, src).to_string())
        }
        "object_creation_expression" | "implicit_object_creation_expression" => {
            match n.child_by_field_name("type") {
                Some(t) => Value::New(type_ref(t, src).name),
                None => Value::Other(text(n, src).into()),
            }
        }
        "argument" | "attribute_argument" | "parenthesized_expression" => n
            .named_child(n.named_child_count().saturating_sub(1))
            .map(|c| value_of(c, src))
            .unwrap_or(Value::Null),
        "lambda_expression" => {
            let param = lambda_param(n, src);
            let Some(body) = n.child_by_field_name("body") else {
                return Value::Other(text(n, src).into());
            };
            match body.kind() {
                "member_access_expression" => match member_of(body, &param, src) {
                    Some(m) => Value::Members(vec![m]),
                    None => Value::Other(text(n, src).into()),
                },
                "anonymous_object_creation_expression" => {
                    let mut c = body.walk();
                    let ms: Vec<String> = body
                        .named_children(&mut c)
                        .filter_map(|m| member_of(m, &param, src))
                        .collect();
                    Value::Members(ms)
                }
                "block" => Value::Lambda {
                    stmts: block_chains(body, src),
                    param,
                },
                "invocation_expression" => Value::Lambda {
                    stmts: chain(body, src, vec![]).into_iter().collect(),
                    param,
                },
                _ => Value::Other(text(n, src).into()),
            }
        }
        _ => Value::Other(text(n, src).to_string()),
    }
}

fn args_of(list: Option<Node>, src: &str) -> Vec<Value> {
    let Some(list) = list else { return vec![] };
    let mut c = list.walk();
    list.named_children(&mut c)
        .map(|a| value_of(a, src))
        .collect()
}

fn chain(n: Node, src: &str, comments: Vec<String>) -> Option<Chain> {
    let mut links = Vec::new();
    let mut cur = n;
    let root = loop {
        match cur.kind() {
            "invocation_expression" => {
                let func = cur.child_by_field_name("function")?;
                let args = args_of(cur.child_by_field_name("arguments"), src);
                match func.kind() {
                    "member_access_expression" => {
                        let nm = func.child_by_field_name("name")?;
                        let t = type_ref(nm, src);
                        links.push(Link {
                            name: t.name,
                            generic: t.args,
                            args,
                            line: line(cur),
                        });
                        cur = func.child_by_field_name("expression")?;
                    }
                    "identifier" | "generic_name" => {
                        let t = type_ref(func, src);
                        links.push(Link {
                            name: t.name,
                            generic: t.args,
                            args,
                            line: line(cur),
                        });
                        break None;
                    }
                    _ => return None,
                }
            }
            "identifier" => break Some(text(cur, src).to_string()),
            _ => return None,
        }
    };
    links.reverse();
    Some(Chain {
        root,
        links,
        comments,
    })
}

fn block_chains(block: Node, src: &str) -> Vec<Chain> {
    let mut out = Vec::new();
    let mut pending: Vec<String> = Vec::new();
    let mut c = block.walk();
    for s in block.named_children(&mut c) {
        match s.kind() {
            "comment" => pending.push(text(s, src).to_string()),
            "expression_statement" => {
                if let Some(e) = s.named_child(0) {
                    out.extend(chain(e, src, std::mem::take(&mut pending)));
                }
                pending.clear();
            }
            _ => pending.clear(),
        }
    }
    out
}

fn attrs_of(n: Node, src: &str) -> Vec<Attr> {
    let mut out = Vec::new();
    let mut c = n.walk();
    for list in n
        .named_children(&mut c)
        .filter(|l| l.kind() == "attribute_list")
    {
        let mut k = list.walk();
        for a in list
            .named_children(&mut k)
            .filter(|a| a.kind() == "attribute")
        {
            let raw = a
                .child_by_field_name("name")
                .map(|x| last_segment(text(x, src)))
                .unwrap_or_default();
            let name = raw.strip_suffix("Attribute").unwrap_or(&raw).to_string();
            let mut args = Vec::new();
            let mut named = Vec::new();
            let mut ac = a.walk();
            for list in a
                .named_children(&mut ac)
                .filter(|x| x.kind() == "attribute_argument_list")
            {
                let mut ic = list.walk();
                for arg in list.named_children(&mut ic) {
                    let value = arg
                        .named_child(arg.named_child_count().saturating_sub(1))
                        .map(|v| value_of(v, src))
                        .unwrap_or(Value::Null);
                    match arg.child_by_field_name("name") {
                        Some(nm) if arg.named_child_count() > 1 => {
                            named.push((text(nm, src).to_string(), value))
                        }
                        _ => args.push(value),
                    }
                }
            }
            out.push(Attr {
                name,
                args,
                named,
                line: line(a),
            });
        }
    }
    out
}

fn modifiers(n: Node, src: &str) -> Vec<String> {
    let mut c = n.walk();
    n.named_children(&mut c)
        .filter(|m| m.kind() == "modifier")
        .map(|m| text(m, src).to_string())
        .collect()
}

/// The comments directly before `n` (no blank line gap is checked).
fn comments_before(n: Node, src: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = n.prev_sibling();
    while let Some(p) = cur {
        if p.kind() != "comment" {
            break;
        }
        out.push(text(p, src).to_string());
        cur = p.prev_sibling();
    }
    out.reverse();
    out
}

fn property(n: Node, src: &str) -> Option<Prop> {
    let ty = type_ref(n.child_by_field_name("type")?, src);
    let name = text(n.child_by_field_name("name")?, src).to_string();
    let mods = modifiers(n, src);
    let mappable = match n.child_by_field_name("accessors") {
        None => false,
        Some(acc) => {
            let mut c = acc.walk();
            let list: Vec<(String, bool)> = acc
                .named_children(&mut c)
                .map(|a| {
                    let kw = text(a, src).split_whitespace().last().unwrap_or("");
                    let has_body = a.child_by_field_name("body").is_some()
                        || a.named_children(&mut a.walk())
                            .any(|x| matches!(x.kind(), "block" | "arrow_expression_clause"));
                    let kind = if text(a, src).contains("set") {
                        "set"
                    } else if text(a, src).contains("init") {
                        "init"
                    } else {
                        "get"
                    };
                    let _ = kw;
                    (kind.to_string(), has_body)
                })
                .collect();
            let setter = list.iter().any(|(k, _)| k == "set" || k == "init");
            let auto_get = list.iter().any(|(k, b)| k == "get" && !b);
            setter || auto_get
        }
    };
    Some(Prop {
        name,
        ty,
        attrs: attrs_of(n, src),
        comments: comments_before(n, src),
        line: line(n),
        public: mods.iter().any(|m| m == "public"),
        is_static: mods.iter().any(|m| m == "static"),
        mappable,
    })
}

fn method(n: Node, src: &str) -> Option<Method> {
    let name = text(n.child_by_field_name("name")?, src).to_string();
    let mut params = Vec::new();
    if let Some(pl) = n.child_by_field_name("parameters") {
        let mut c = pl.walk();
        for p in pl.named_children(&mut c) {
            if let (Some(t), Some(nm)) =
                (p.child_by_field_name("type"), p.child_by_field_name("name"))
            {
                params.push((type_ref(t, src), text(nm, src).to_string()));
            }
        }
    }
    let body = n
        .child_by_field_name("body")
        .map(|b| block_chains(b, src))
        .unwrap_or_default();
    Some(Method { name, params, body })
}

fn class(n: Node, src: &str, file: &str, nullable: bool) -> Option<Class> {
    let name = text(n.child_by_field_name("name")?, src).to_string();
    let mut bases = Vec::new();
    let mut c = n.walk();
    for bl in n.named_children(&mut c).filter(|b| b.kind() == "base_list") {
        let mut k = bl.walk();
        bases.extend(bl.named_children(&mut k).filter_map(|b| match b.kind() {
            "comment" => None,
            "primary_constructor_base_type" => b.named_child(0).map(|t| type_ref(t, src)),
            _ => Some(type_ref(b, src)),
        }));
    }
    let mut cls = Class {
        name,
        file: file.to_string(),
        line: line(n),
        nullable,
        bases,
        attrs: attrs_of(n, src),
        comments: comments_before(n, src),
        ..Class::default()
    };
    if let Some(body) = n.child_by_field_name("body") {
        let mut c = body.walk();
        for m in body.named_children(&mut c) {
            match m.kind() {
                "property_declaration" => cls.props.extend(property(m, src)),
                "method_declaration" => cls.methods.extend(method(m, src)),
                _ => {}
            }
        }
    }
    Some(cls)
}

fn first_error_line(n: Node) -> Option<u32> {
    if !n.has_error() {
        return None;
    }
    if n.is_error() || n.is_missing() {
        return Some(line(n));
    }
    let mut c = n.walk();
    let found = n.children(&mut c).find_map(first_error_line);
    found.or(Some(line(n)))
}

fn walk(n: Node, src: &str, file: &str, nullable: bool, out: &mut Parsed) {
    let mut c = n.walk();
    for ch in n.named_children(&mut c) {
        match ch.kind() {
            "class_declaration" => out.classes.extend(class(ch, src, file, nullable)),
            "enum_declaration" => {
                let name = ch
                    .child_by_field_name("name")
                    .map(|x| text(x, src).to_string())
                    .unwrap_or_default();
                let mut members = Vec::new();
                if let Some(b) = ch.child_by_field_name("body") {
                    let mut k = b.walk();
                    members.extend(
                        b.named_children(&mut k)
                            .filter(|m| m.kind() == "enum_member_declaration")
                            .filter_map(|m| m.child_by_field_name("name"))
                            .map(|m| text(m, src).to_string()),
                    );
                }
                out.enums.push(EnumDecl {
                    name,
                    members,
                    comments: comments_before(ch, src),
                });
            }
            "namespace_declaration" => {
                if let Some(b) = ch.child_by_field_name("body") {
                    walk(b, src, file, nullable, out);
                }
            }
            "file_scoped_namespace_declaration" | "declaration_list" => {
                walk(ch, src, file, nullable, out)
            }
            _ => {}
        }
    }
}

/// Parse one C# file. Syntax errors are noted, not fatal: whatever the
/// tree recovered is returned.
pub fn parse(file: &str, src: &str) -> Parsed {
    let mut p = Parser::new();
    p.set_language(&tree_sitter_c_sharp::LANGUAGE.into())
        .expect("the C# grammar loads");
    let Some(tree) = p.parse(src, None) else {
        return Parsed {
            error_line: Some(1),
            ..Parsed::default()
        };
    };
    let root = tree.root_node();
    let nullable = {
        let mut c = root.walk();
        let found = root
            .named_children(&mut c)
            .any(|n| n.kind() == "preproc_nullable" && text(n, src).contains("enable"));
        found
    };
    let mut out = Parsed {
        error_line: first_error_line(root),
        ..Parsed::default()
    };
    walk(root, src, file, nullable, &mut out);
    out
}

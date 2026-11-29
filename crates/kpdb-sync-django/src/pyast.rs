//! Tree-sitter helpers: parse Python and turn expression nodes into a small
//! value type. Nothing is evaluated; an expression the helpers do not
//! understand is [`Py::Other`], which callers report as unmapped.

use tree_sitter::{Node, Parser, Tree};

/// A statically understood Python expression.
#[derive(Debug, Clone, PartialEq)]
pub enum Py {
    Str(String),
    Int(i64),
    Float(f64),
    Bool(bool),
    None,
    /// A name or dotted attribute chain, as written.
    Name(String),
    Call(PyCall),
    /// A list, tuple or set literal.
    List(Vec<Py>),
    /// Anything else, as source text.
    Other(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct PyCall {
    /// The callee as written (`models.CharField`).
    pub func: String,
    pub args: Vec<Py>,
    pub kwargs: Vec<(String, Py)>,
}

impl PyCall {
    /// The last segment of the callee (`CharField`).
    pub fn func_name(&self) -> &str {
        last_segment(&self.func)
    }

    pub fn kwarg(&self, name: &str) -> Option<&Py> {
        self.kwargs.iter().find(|(k, _)| k == name).map(|(_, v)| v)
    }
}

pub fn last_segment(dotted: &str) -> &str {
    dotted.rsplit('.').next().unwrap_or(dotted)
}

impl Py {
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Py::Str(s) => Some(s),
            _ => None,
        }
    }

    pub fn as_int(&self) -> Option<i64> {
        match self {
            Py::Int(i) => Some(*i),
            _ => None,
        }
    }

    pub fn is_true(&self) -> bool {
        matches!(self, Py::Bool(true))
    }
}

pub fn parse(source: &str) -> Option<Tree> {
    let mut parser = Parser::new();
    parser
        .set_language(&tree_sitter_python::LANGUAGE.into())
        .ok()?;
    parser.parse(source, None)
}

pub fn text<'a>(node: Node, src: &'a str) -> &'a str {
    &src[node.byte_range()]
}

/// 1-based line of a node.
pub fn line(node: Node) -> u32 {
    node.start_position().row as u32 + 1
}

/// Named children, skipping comments.
pub fn children<'t>(node: Node<'t>) -> Vec<Node<'t>> {
    let mut cursor = node.walk();
    node.named_children(&mut cursor)
        .filter(|c| c.kind() != "comment")
        .collect()
}

/// Every syntax error or missing node under `node`, as 1-based lines.
pub fn error_lines(node: Node) -> Vec<u32> {
    let mut out = Vec::new();
    fn go(n: Node, out: &mut Vec<u32>) {
        if n.is_error() || n.is_missing() {
            out.push(line(n));
            return;
        }
        if n.has_error() {
            let mut c = n.walk();
            for ch in n.children(&mut c) {
                go(ch, out);
            }
        }
    }
    go(node, &mut out);
    out
}

fn unquote(raw: &str) -> Option<String> {
    let split = raw.find(['"', '\''])?;
    let (prefix, body) = raw.split_at(split);
    let prefix = prefix.to_ascii_lowercase();
    if prefix.contains('f') || prefix.contains('b') {
        return None;
    }
    let quote = &body[..1];
    let triple = quote.repeat(3);
    let inner = if body.len() >= 6 && body.starts_with(&triple) && body.ends_with(&triple) {
        &body[3..body.len() - 3]
    } else if body.len() >= 2 && body.ends_with(quote) {
        &body[1..body.len() - 1]
    } else {
        return None;
    };
    if prefix.contains('r') {
        return Some(inner.to_string());
    }
    let mut out = String::new();
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('r') => out.push('\r'),
            Some('\n') => {}
            Some(o @ ('\\' | '\'' | '"')) => out.push(o),
            Some(o) => {
                out.push('\\');
                out.push(o);
            }
            None => out.push('\\'),
        }
    }
    Some(out)
}

/// A call's arguments.
fn call_of(node: Node, src: &str) -> Py {
    let func = node
        .child_by_field_name("function")
        .map(|f| text(f, src).to_string())
        .unwrap_or_default();
    let mut call = PyCall {
        func,
        args: Vec::new(),
        kwargs: Vec::new(),
    };
    if let Some(args) = node.child_by_field_name("arguments") {
        if args.kind() != "argument_list" {
            return Py::Other(text(node, src).to_string());
        }
        for a in children(args) {
            if a.kind() == "keyword_argument" {
                let name = a
                    .child_by_field_name("name")
                    .map(|n| text(n, src).to_string())
                    .unwrap_or_default();
                let value = a
                    .child_by_field_name("value")
                    .map_or(Py::Other(String::new()), |v| expr(v, src));
                call.kwargs.push((name, value));
            } else {
                call.args.push(expr(a, src));
            }
        }
    }
    Py::Call(call)
}

pub fn expr(node: Node, src: &str) -> Py {
    match node.kind() {
        "string" | "concatenated_string" => {
            let mut cursor = node.walk();
            let parts: Option<Vec<String>> = if node.kind() == "string" {
                unquote(text(node, src)).map(|s| vec![s])
            } else {
                node.named_children(&mut cursor)
                    .filter(|c| c.kind() == "string")
                    .map(|c| unquote(text(c, src)))
                    .collect()
            };
            match parts {
                Some(p) => Py::Str(p.concat()),
                None => Py::Other(text(node, src).to_string()),
            }
        }
        "integer" => text(node, src)
            .replace('_', "")
            .parse()
            .map_or_else(|_| Py::Other(text(node, src).to_string()), Py::Int),
        "float" => text(node, src)
            .replace('_', "")
            .parse()
            .map_or_else(|_| Py::Other(text(node, src).to_string()), Py::Float),
        "true" => Py::Bool(true),
        "false" => Py::Bool(false),
        "none" => Py::None,
        "identifier" | "attribute" => Py::Name(text(node, src).to_string()),
        "call" => call_of(node, src),
        "list" | "tuple" | "set" => {
            Py::List(children(node).into_iter().map(|c| expr(c, src)).collect())
        }
        "parenthesized_expression" => match children(node).first() {
            Some(inner) => expr(*inner, src),
            None => Py::Other(text(node, src).to_string()),
        },
        "unary_operator" if text(node, src).starts_with('-') => {
            match node.child_by_field_name("argument").map(|a| expr(a, src)) {
                Some(Py::Int(i)) => Py::Int(-i),
                Some(Py::Float(f)) => Py::Float(-f),
                _ => Py::Other(text(node, src).to_string()),
            }
        }
        _ => Py::Other(text(node, src).to_string()),
    }
}

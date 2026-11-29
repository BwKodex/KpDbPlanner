//! A structural index of a `models.py` (byte ranges of the parts sync cares
//! about) and plain text edits on those ranges. Nothing here changes bytes
//! outside the ranges it is told to change.

use std::ops::Range;

use tree_sitter::Node;

use crate::pyast::{self, children, expr, text, Py};

/// One argument of a call.
#[derive(Debug, Clone)]
pub struct Arg {
    pub range: Range<usize>,
    /// The keyword, for `name=value`.
    pub name: Option<String>,
    pub value: Range<usize>,
}

#[derive(Debug, Clone)]
pub struct Call {
    /// The whole call expression.
    pub whole: Range<usize>,
    /// The last segment of the callee (`CharField` of `models.CharField`).
    pub func_tail: Range<usize>,
    pub args: Vec<Arg>,
    /// Just after the opening parenthesis.
    pub open: usize,
}

impl Call {
    pub fn kwarg(&self, name: &str) -> Option<&Arg> {
        self.args.iter().find(|a| a.name.as_deref() == Some(name))
    }

    pub fn positional(&self) -> Vec<&Arg> {
        self.args.iter().filter(|a| a.name.is_none()).collect()
    }
}

/// `attr = models.X(...)  # kpdb:<table>.<field>`
#[derive(Debug, Clone)]
pub struct Field {
    pub attr: String,
    pub stmt: Range<usize>,
    /// The statement's whole lines, newline included.
    pub lines: Range<usize>,
    pub call: Call,
    pub marker: Option<String>,
}

/// An item of a `Meta` list (`indexes`, `constraints`).
#[derive(Debug, Clone)]
pub struct ListItem {
    pub range: Range<usize>,
    /// The `name=` argument.
    pub name: Option<String>,
    /// The callee's last segment (`Index`, `UniqueConstraint`, ...).
    pub func: String,
}

#[derive(Debug, Clone)]
pub struct MetaAssign {
    pub key: String,
    pub stmt: Range<usize>,
    pub lines: Range<usize>,
    pub value: Range<usize>,
    /// The items, when the value is a list.
    pub items: Vec<ListItem>,
    /// Just after `[` and at `]`, when the value is a list.
    pub list: Option<(usize, usize)>,
}

#[derive(Debug, Clone)]
pub struct Meta {
    pub range: Range<usize>,
    pub assigns: Vec<MetaAssign>,
    /// The indentation of the options.
    pub indent: String,
    /// Where a new option goes: the end of the last statement's line.
    pub append_at: usize,
}

#[derive(Debug, Clone)]
pub struct Class {
    pub name: String,
    /// The class's whole lines, newline included.
    pub lines: Range<usize>,
    /// The end of the header line (after `:` and any comment), before its newline.
    pub header_end: usize,
    pub marker: Option<String>,
    pub indent: String,
    /// The docstring statement, with its string literal.
    pub docstring: Option<(Range<usize>, Range<usize>)>,
    pub fields: Vec<Field>,
    pub pk_stmt: Option<Range<usize>>,
    pub meta: Option<Meta>,
    /// Where a new field goes: after the last field (or docstring, or header).
    pub insert_field_at: usize,
}

pub fn line_start(src: &str, pos: usize) -> usize {
    src[..pos].rfind('\n').map_or(0, |i| i + 1)
}

/// The end of the line holding `pos`, newline included.
pub fn line_end_incl(src: &str, pos: usize) -> usize {
    src[pos..].find('\n').map_or(src.len(), |i| pos + i + 1)
}

pub fn line_end(src: &str, pos: usize) -> usize {
    src[pos..].find('\n').map_or(src.len(), |i| pos + i)
}

/// The `kpdb:` marker in a comment between `from` and the end of the line
/// holding `to`.
fn marker_in(src: &str, from: usize, to: usize) -> Option<String> {
    let text = &src[from..line_end(src, to.min(src.len()))];
    let at = text.rfind("# kpdb:")?;
    text[at + "# kpdb:".len()..]
        .split_whitespace()
        .next()
        .map(String::from)
}

fn call_of(node: Node, src: &str) -> Option<Call> {
    if node.kind() != "call" {
        return None;
    }
    let func = node.child_by_field_name("function")?;
    let tail = match func.kind() {
        "attribute" => func.child_by_field_name("attribute")?,
        _ => func,
    };
    let list = node.child_by_field_name("arguments")?;
    if list.kind() != "argument_list" {
        return None;
    }
    let args = children(list)
        .into_iter()
        .map(|a| {
            if a.kind() == "keyword_argument" {
                let value = a
                    .child_by_field_name("value")
                    .map_or(a.byte_range(), |v| v.byte_range());
                Arg {
                    range: a.byte_range(),
                    name: a
                        .child_by_field_name("name")
                        .map(|n| text(n, src).to_string()),
                    value,
                }
            } else {
                Arg {
                    range: a.byte_range(),
                    name: None,
                    value: a.byte_range(),
                }
            }
        })
        .collect();
    Some(Call {
        whole: node.byte_range(),
        func_tail: tail.byte_range(),
        args,
        open: list.start_byte() + 1,
    })
}

fn assignment(stmt: Node) -> Option<(Node, Node)> {
    let assign = children(stmt)
        .into_iter()
        .find(|c| c.kind() == "assignment")?;
    Some((
        assign.child_by_field_name("left")?,
        assign.child_by_field_name("right")?,
    ))
}

fn meta_of(node: Node, src: &str) -> Meta {
    let body = node.child_by_field_name("body");
    let mut assigns = Vec::new();
    let mut indent = "        ".to_string();
    let mut append_at = line_end_incl(src, node.end_byte().saturating_sub(1));
    if let Some(body) = body {
        let start = line_start(src, body.start_byte());
        indent = src[start..body.start_byte()].to_string();
        for stmt in children(body) {
            append_at = line_end_incl(src, stmt.end_byte().saturating_sub(1));
            let Some((left, right)) = assignment(stmt) else {
                continue;
            };
            let mut items = Vec::new();
            let mut list = None;
            if right.kind() == "list" {
                list = Some((right.start_byte() + 1, right.end_byte() - 1));
                for it in children(right) {
                    let call = call_of(it, src);
                    items.push(ListItem {
                        range: it.byte_range(),
                        name: call.as_ref().and_then(|c| {
                            let a = c.kwarg("name")?;
                            match expr_of(&src[a.value.clone()]) {
                                Py::Str(s) => Some(s),
                                _ => None,
                            }
                        }),
                        func: call
                            .map(|c| src[c.func_tail].to_string())
                            .unwrap_or_default(),
                    });
                }
            }
            assigns.push(MetaAssign {
                key: text(left, src).to_string(),
                stmt: stmt.byte_range(),
                lines: line_start(src, stmt.start_byte())
                    ..line_end_incl(src, stmt.end_byte().saturating_sub(1)),
                value: right.byte_range(),
                items,
                list,
            });
        }
    }
    Meta {
        range: node.byte_range(),
        assigns,
        indent,
        append_at,
    }
}

/// A standalone expression's value (`"x"` to `Str`).
fn expr_of(code: &str) -> Py {
    let wrapped = format!("_ = {code}");
    let Some(tree) = pyast::parse(&wrapped) else {
        return Py::Other(code.into());
    };
    let root = tree.root_node();
    children(root)
        .first()
        .and_then(|s| assignment(*s))
        .map_or(Py::Other(code.into()), |(_, r)| expr(r, &wrapped))
}

fn class_of(node: Node, outer: Node, src: &str) -> Option<Class> {
    let name = text(node.child_by_field_name("name")?, src).to_string();
    let body = node.child_by_field_name("body")?;
    let colon = {
        let mut c = node.walk();
        let found = node.children(&mut c).find(|n| n.kind() == ":");
        found
    };
    let header_end = colon.map_or(node.start_byte(), |c| line_end(src, c.end_byte()));
    let marker = colon.and_then(|c| marker_in(src, c.end_byte(), c.end_byte()));
    let first = children(body)
        .first()
        .map_or(body.start_byte(), |s| s.start_byte());
    let indent = src[line_start(src, first)..first].to_string();
    let mut class = Class {
        name,
        lines: line_start(src, outer.start_byte())
            ..line_end_incl(src, outer.end_byte().saturating_sub(1)),
        header_end,
        marker,
        indent,
        docstring: None,
        fields: Vec::new(),
        pk_stmt: None,
        meta: None,
        insert_field_at: line_end_incl(src, header_end),
    };
    for (i, stmt) in children(body).into_iter().enumerate() {
        if stmt.kind() == "class_definition"
            && stmt.child_by_field_name("name").map(|n| text(n, src)) == Some("Meta")
        {
            class.meta = Some(meta_of(stmt, src));
            continue;
        }
        if stmt.kind() != "expression_statement" {
            continue;
        }
        if i == 0 {
            if let Some(s) = children(stmt).into_iter().find(|c| c.kind() == "string") {
                class.docstring = Some((stmt.byte_range(), s.byte_range()));
                class.insert_field_at = line_end_incl(src, stmt.end_byte().saturating_sub(1));
                continue;
            }
        }
        let Some((left, right)) = assignment(stmt) else {
            continue;
        };
        let Some(call) = call_of(right, src) else {
            continue;
        };
        let tail = &src[call.func_tail.clone()];
        if left.kind() != "identifier" {
            continue;
        }
        if tail == "CompositePrimaryKey" {
            class.pk_stmt = Some(stmt.byte_range());
            continue;
        }
        let end = stmt.end_byte().saturating_sub(1);
        class.insert_field_at = line_end_incl(src, end);
        class.fields.push(Field {
            attr: text(left, src).to_string(),
            stmt: stmt.byte_range(),
            lines: line_start(src, stmt.start_byte())..line_end_incl(src, end),
            marker: marker_in(src, stmt.start_byte(), end),
            call,
        });
    }
    Some(class)
}

/// The top-level classes of a file.
pub fn index(src: &str) -> Vec<Class> {
    let Some(tree) = pyast::parse(src) else {
        return Vec::new();
    };
    let root = tree.root_node();
    let mut out = Vec::new();
    for n in children(root) {
        let inner = if n.kind() == "decorated_definition" {
            n.child_by_field_name("definition").unwrap_or(n)
        } else {
            n
        };
        if inner.kind() == "class_definition" {
            out.extend(class_of(inner, n, src));
        }
    }
    out
}

/// One replacement of a byte range (an insertion has an empty range).
#[derive(Debug, Clone, PartialEq)]
pub struct TextEdit {
    pub range: Range<usize>,
    pub text: String,
}

/// Apply non-overlapping edits. Returns `None` when two overlap.
pub fn apply(src: &str, edits: &[TextEdit]) -> Option<String> {
    let mut sorted: Vec<&TextEdit> = edits.iter().collect();
    sorted.sort_by_key(|e| (e.range.start, e.range.end));
    for w in sorted.windows(2) {
        if w[0].range.end > w[1].range.start {
            return None;
        }
    }
    let mut out = String::with_capacity(src.len());
    let mut at = 0;
    for e in sorted {
        out.push_str(&src[at..e.range.start]);
        out.push_str(&e.text);
        at = e.range.end;
    }
    out.push_str(&src[at..]);
    Some(out)
}

/// Whether the file parses without syntax errors.
pub fn parses(src: &str) -> bool {
    pyast::parse(src).is_some_and(|t| pyast::error_lines(t.root_node()).is_empty())
}

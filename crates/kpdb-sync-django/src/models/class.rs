//! One model class: its fields, `Meta` and docstring.

use kpdb_core::import::model::*;
use tree_sitter::Node;

use super::{default_of, is_plain_model_base, plain_column, Col, Model, Relation, Walk};
use crate::pyast::{self, children, expr, line, text, Py};

/// What a `Meta` class says.
#[derive(Default)]
struct Meta {
    db_table: Option<String>,
    app_label: Option<String>,
    comment: Option<String>,
    unique: Vec<SourceUnique>,
    indexes: Vec<SourceIndex>,
    checks: Vec<SourceCheck>,
    abstract_: bool,
    unmanaged: bool,
}

/// `Meta` options that do not change the schema; never reported.
const HARMLESS_META: [&str; 11] = [
    "ordering",
    "verbose_name",
    "verbose_name_plural",
    "get_latest_by",
    "default_permissions",
    "permissions",
    "default_related_name",
    "base_manager_name",
    "default_manager_name",
    "select_on_save",
    "required_db_features",
];

/// Whether a class with a base other than `models.Model` is a model that
/// import skips (as opposed to a helper such as a `TextChoices`).
fn looks_like_model(body: Node, src: &str, bases: &[String]) -> bool {
    bases.iter().any(|b| b.contains("Model"))
        || children(body).into_iter().any(|stmt| {
            if stmt.kind() == "class_definition" {
                return stmt.child_by_field_name("name").map(|n| text(n, src)) == Some("Meta");
            }
            children(stmt)
                .iter()
                .find(|c| c.kind() == "assignment")
                .and_then(|a| a.child_by_field_name("right"))
                .is_some_and(|r| matches!(expr(r, src), Py::Call(c) if is_field_like(&c)))
        })
}

/// The Id rule of the Project format.
fn valid_id(id: &str) -> bool {
    let mut chars = id.chars();
    matches!(chars.next(), Some(c) if c.is_ascii_lowercase() || c.is_ascii_digit())
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-')
}

/// `pk = models.CompositePrimaryKey("a", "b")`: the attribute names.
fn composite_pk(stmt: &[Node], src: &str) -> Option<Vec<String>> {
    let right = stmt
        .iter()
        .find(|c| c.kind() == "assignment")?
        .child_by_field_name("right")?;
    match expr(right, src) {
        Py::Call(c) if c.func_name() == "CompositePrimaryKey" => Some(
            c.args
                .iter()
                .filter_map(|a| a.as_str().map(String::from))
                .collect(),
        ),
        _ => None,
    }
}

/// The `kpdb:<id>` marker in the comment after `offset` on `line` (1-based).
pub(super) fn marker_after(src: &str, line: u32, offset: usize) -> Option<String> {
    let text = src.lines().nth(line as usize - 1)?;
    let rest = text.get(offset..)?;
    let at = rest.find("# kpdb:")?;
    let id = rest[at + "# kpdb:".len()..].split_whitespace().next()?;
    Some(id.to_string())
}

/// A call that is meant to declare a model field.
fn is_field_like(call: &pyast::PyCall) -> bool {
    let name = call.func_name();
    (call.func.starts_with("models.") && name != "Manager") || name.ends_with("Field")
}

impl Walk<'_> {
    fn unmapped(&mut self, node: Node, message: String) {
        self.unmapped_code(crate::codes::UNMAPPED, node, message);
    }

    fn unmapped_code(&mut self, code: &'static str, node: Node, message: String) {
        self.diagnostics
            .push(super::diag(code, message, &self.file.path, line(node)));
    }

    pub(super) fn class(&mut self, node: Node) {
        let file = self.file;
        let src = &file.text;
        let name = node
            .child_by_field_name("name")
            .map(|n| text(n, src).to_string())
            .unwrap_or_default();
        let bases: Vec<String> = node
            .child_by_field_name("superclasses")
            .map(|s| {
                children(s)
                    .iter()
                    .map(|c| text(*c, src).to_string())
                    .collect()
            })
            .unwrap_or_default();
        let Some(body) = node.child_by_field_name("body") else {
            return;
        };
        if !is_plain_model_base(&bases) {
            if !bases.is_empty() && looks_like_model(body, src, &bases) {
                self.unmapped(
                    node,
                    format!(
                        "`{name}` inherits from `{}`; inheritance is not resolved statically, the model is not imported",
                        bases.join(", ")
                    ),
                );
            }
            return;
        }
        let mut cols = Vec::new();
        let mut explicit_pk = Vec::new();
        let mut meta_node = None;
        let mut docstring = None;
        let mut composite = None;
        for (i, stmt) in children(body).into_iter().enumerate() {
            if stmt.kind() == "class_definition"
                && stmt.child_by_field_name("name").map(|n| text(n, src)) == Some("Meta")
            {
                meta_node = Some(stmt);
                continue;
            }
            if stmt.kind() != "expression_statement" {
                continue;
            }
            let inner = children(stmt);
            if i == 0 {
                if let Some(Py::Str(d)) = inner
                    .first()
                    .filter(|c| c.kind() == "string")
                    .map(|c| expr(*c, src))
                {
                    docstring = Some(d.trim().to_string());
                    continue;
                }
            }
            if let Some(attrs) = composite_pk(&inner, src) {
                composite = Some(attrs);
                continue;
            }
            if let Some((col, pk)) = self.field(&inner) {
                if pk {
                    explicit_pk.push(col.name.clone());
                }
                cols.push(col);
            }
        }
        if let Some(attrs) = composite {
            let mapped: Vec<String> = attrs
                .iter()
                .filter_map(|a| cols.iter().find(|c| &c.attr == a).map(|c| c.name.clone()))
                .collect();
            if mapped.len() == attrs.len() {
                explicit_pk = mapped;
            } else {
                self.unmapped(
                    node,
                    format!("the composite primary key of `{name}` names fields that were not found; ignored"),
                );
            }
        }
        if explicit_pk.is_empty() {
            let mut id = SourceColumn::new("integer");
            id.bits = Some(32);
            id.identity = true;
            id.nullable = false;
            cols.insert(
                0,
                Col {
                    attr: "id".into(),
                    name: "id".into(),
                    column: id,
                    fk: None,
                    unique: false,
                    index: false,
                    line: line(node),
                    marker: None,
                },
            );
            explicit_pk.push("id".into());
        }
        let meta = meta_node.map(|m| self.meta(m, &cols)).unwrap_or_default();
        if meta.abstract_ {
            self.unmapped(
                node,
                format!("`{name}` is an abstract model; it has no table, and models inheriting from it are not imported"),
            );
            return;
        }
        if meta.unmanaged {
            self.unmapped(
                node,
                format!("`{name}` is an unmanaged model (`managed = False`); not imported"),
            );
            return;
        }
        let colon = {
            let mut c = node.walk();
            let found = node.children(&mut c).find(|n| n.kind() == ":");
            found
        };
        let mut marker = colon.and_then(|c| marker_after(src, line(c), c.end_position().column));
        if let Some(m) = marker.take_if(|m| !valid_id(m)) {
            self.unmapped_code(
                crate::codes::BAD_MARKER,
                node,
                format!("the marker `kpdb:{m}` of `{name}` is not a valid Id; ignored"),
            );
        }
        let app = meta.app_label.unwrap_or_else(|| self.app.clone());
        let table = meta
            .db_table
            .unwrap_or_else(|| format!("{app}_{}", name.to_lowercase()));
        self.models.push(Model {
            app,
            class: name,
            table,
            file: self.file.path.clone(),
            cols,
            primary_key: explicit_pk,
            comment: meta.comment.or(docstring),
            unique: meta.unique,
            indexes: meta.indexes,
            checks: meta.checks,
            marker,
        });
    }

    /// A field assignment, with whether it is a primary key.
    fn field(&mut self, stmt: &[Node]) -> Option<(Col, bool)> {
        let file = self.file;
        let src = &file.text;
        let assign = stmt.iter().find(|c| c.kind() == "assignment")?;
        let (left, right) = (
            assign.child_by_field_name("left")?,
            assign.child_by_field_name("right")?,
        );
        if left.kind() != "identifier" {
            return None;
        }
        let attr = text(left, src).to_string();
        let Py::Call(call) = expr(right, src) else {
            return None;
        };
        let kind = call.func_name();
        let relation = matches!(kind, "ForeignKey" | "OneToOneField");
        let mut column = if relation {
            SourceColumn::new("integer")
        } else if let Some(c) = plain_column(kind, &call) {
            c
        } else {
            if is_field_like(&call) {
                let why = if kind == "ManyToManyField" {
                    "its implicit join table is not modelled"
                } else {
                    "this field type has no mapping"
                };
                self.unmapped(
                    *assign,
                    format!("field `{attr}` is a `{kind}`; {why}, so the field is not imported"),
                );
            }
            return None;
        };
        let mut fk = None;
        if relation {
            let target = match call.args.first().or_else(|| call.kwarg("to")) {
                Some(Py::Str(s) | Py::Name(s)) => s.clone(),
                _ => String::new(),
            };
            let on_delete = match call.kwarg("on_delete") {
                Some(Py::Name(n)) => match pyast::last_segment(n) {
                    "CASCADE" => Some("cascade"),
                    "SET_NULL" => Some("set_null"),
                    "SET_DEFAULT" => Some("set_default"),
                    "RESTRICT" => Some("restrict"),
                    _ => None,
                },
                _ => None,
            };
            fk = Some(Relation {
                target,
                on_delete: on_delete.map(String::from),
                to_field: call
                    .kwarg("to_field")
                    .and_then(Py::as_str)
                    .map(String::from),
                constraint: !matches!(call.kwarg("db_constraint"), Some(Py::Bool(false))),
            });
        }
        let pk = call.kwarg("primary_key").is_some_and(Py::is_true);
        column.nullable = call.kwarg("null").is_some_and(Py::is_true);
        column.default = match call.kwarg("db_default") {
            Some(Py::Call(c)) if c.func_name() == "RawSQL" => c
                .args
                .first()
                .and_then(Py::as_str)
                .map(|t| SourceDefault::Expression { text: t.into() }),
            _ => call.kwarg("default").and_then(default_of),
        };
        if column.default.is_none() && !matches!(call.kwarg("default"), None | Some(Py::None)) {
            self.unmapped(
                *assign,
                format!("the default of field `{attr}` is not a literal; it is not imported"),
            );
        }
        column.comment = call
            .kwarg("db_comment")
            .and_then(Py::as_str)
            .map(String::from);
        let name = call.kwarg("db_column").and_then(Py::as_str).map_or_else(
            || {
                if relation {
                    format!("{attr}_id")
                } else {
                    attr.clone()
                }
            },
            String::from,
        );
        let unique = kind == "OneToOneField" || call.kwarg("unique").is_some_and(Py::is_true);
        let index = call.kwarg("db_index").is_some_and(Py::is_true);
        let marker = (line(*assign)..=assign.end_position().row as u32 + 1)
            .find_map(|l| marker_after(src, l, 0))
            .and_then(|m| m.split_once('.').map(|(_, f)| f.to_string()))
            .filter(|f| valid_id(f));
        Some((
            Col {
                attr,
                name,
                column,
                fk,
                unique,
                index,
                line: line(*assign),
                marker,
            },
            pk,
        ))
    }

    fn meta(&mut self, node: Node, cols: &[Col]) -> Meta {
        let file = self.file;
        let src = &file.text;
        let mut meta = Meta::default();
        let Some(body) = node.child_by_field_name("body") else {
            return meta;
        };
        let columns = |v: &Py| -> Option<Vec<String>> {
            let items = match v {
                Py::List(items) => items.clone(),
                Py::Str(_) => vec![v.clone()],
                _ => return None,
            };
            items
                .iter()
                .map(|i| {
                    let a = i.as_str()?.trim_start_matches('-');
                    cols.iter().find(|c| c.attr == a).map(|c| c.name.clone())
                })
                .collect()
        };
        for stmt in children(body) {
            let inner = children(stmt);
            let Some(assign) = inner.iter().find(|c| c.kind() == "assignment") else {
                continue;
            };
            let (Some(left), Some(right)) = (
                assign.child_by_field_name("left"),
                assign.child_by_field_name("right"),
            ) else {
                continue;
            };
            let key = text(left, src);
            let value = expr(right, src);
            match (key, &value) {
                ("db_table", Py::Str(s)) => meta.db_table = Some(s.clone()),
                ("app_label", Py::Str(s)) => meta.app_label = Some(s.clone()),
                ("db_table_comment", Py::Str(s)) => meta.comment = Some(s.clone()),
                ("unique_together", Py::List(sets)) => {
                    // a flat tuple of names is a single set
                    let sets = if sets.iter().all(|s| matches!(s, Py::Str(_))) {
                        vec![value.clone()]
                    } else {
                        sets.clone()
                    };
                    for set in sets {
                        if let Some(columns) = columns(&set) {
                            meta.unique.push(SourceUnique {
                                name: None,
                                columns,
                            });
                        }
                    }
                }
                ("indexes", Py::List(items)) => {
                    for i in items {
                        let Py::Call(c) = i else { continue };
                        if let Some(columns) = c.kwarg("fields").and_then(columns) {
                            meta.indexes.push(SourceIndex {
                                name: c.kwarg("name").and_then(Py::as_str).map(String::from),
                                columns,
                                unique: false,
                            });
                        }
                    }
                }
                ("constraints", Py::List(items)) => {
                    for i in items {
                        let Py::Call(c) = i else { continue };
                        let name = c.kwarg("name").and_then(Py::as_str).map(String::from);
                        match c.func_name() {
                            "UniqueConstraint" => {
                                if let Some(columns) = c.kwarg("fields").and_then(columns) {
                                    meta.unique.push(SourceUnique { name, columns });
                                }
                            }
                            "CheckConstraint" => {
                                let q = c.kwarg("condition").or_else(|| c.kwarg("check"));
                                if let Some(Py::Call(q)) = q {
                                    if let Some(Py::Call(raw)) = q.args.first() {
                                        if let Some(e) = raw.args.first().and_then(Py::as_str) {
                                            meta.checks.push(SourceCheck {
                                                name,
                                                expression: e.to_string(),
                                            });
                                        }
                                    }
                                }
                            }
                            _ => {}
                        }
                    }
                }
                ("abstract", Py::Bool(true)) => meta.abstract_ = true,
                ("managed", Py::Bool(false)) => meta.unmanaged = true,
                ("abstract" | "managed", _) => {}
                (k, _) if HARMLESS_META.contains(&k) => {}
                (k, _) => self.unmapped(
                    *assign,
                    format!("Meta option `{k}` is not imported (or its value is not understood)"),
                ),
            }
        }
        meta
    }
}

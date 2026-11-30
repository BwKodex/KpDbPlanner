//! Walking the syntax tree of a `models.py` for model classes.

use kpdb_core::import::model::*;
use kpdb_core::Diagnostic;

use crate::pyast::{self, children, Py, PyCall};
use crate::PyFile;

mod class;

/// A column found in a model body, before references are resolved.
#[derive(Debug)]
pub struct Col {
    /// The Python attribute name.
    pub attr: String,
    pub name: String,
    pub column: SourceColumn,
    pub fk: Option<Relation>,
    pub unique: bool,
    pub index: bool,
    pub line: u32,
    /// The Field Id of a `# kpdb:<table>.<field>` marker on the statement.
    pub marker: Option<String>,
}

/// A `ForeignKey` or `OneToOneField` as written.
#[derive(Debug)]
pub struct Relation {
    /// The target as written: a string (`"app.Model"`, `"self"`) or a name.
    pub target: String,
    pub on_delete: Option<String>,
    pub to_field: Option<String>,
    /// `db_constraint=False`: a column without a database constraint.
    pub constraint: bool,
}

#[derive(Debug)]
pub struct Model {
    pub app: String,
    pub class: String,
    pub table: String,
    pub file: String,
    pub cols: Vec<Col>,
    pub primary_key: Vec<String>,
    pub comment: Option<String>,
    pub unique: Vec<SourceUnique>,
    pub indexes: Vec<SourceIndex>,
    pub checks: Vec<SourceCheck>,
    /// The Id of a `# kpdb:<id>` marker on the class line.
    pub marker: Option<String>,
}

/// The app label of a `models.py` (or `models/<x>.py`): its folder's name.
fn app_label(path: &str) -> String {
    let parts: Vec<&str> = path.split(['/', '\\']).collect();
    let mut dirs = parts[..parts.len().saturating_sub(1)].to_vec();
    if dirs.last() == Some(&"models") {
        dirs.pop();
    }
    dirs.last().map_or("app", |d| d).to_string()
}

pub fn diag(code: &'static str, message: String, file: &str, line: u32) -> Diagnostic {
    Diagnostic {
        severity: kpdb_core::Severity::Warning,
        code,
        message,
        file: Some(file.to_string()),
        line: Some(line),
        id_path: None,
    }
}

fn is_plain_model_base(bases: &[String]) -> bool {
    matches!(bases, [b] if b == "models.Model" || b == "Model")
}

/// Field class to column, for the classes with a direct column.
fn plain_column(class: &str, call: &PyCall) -> Option<SourceColumn> {
    let len = || {
        call.kwarg("max_length")
            .and_then(Py::as_int)
            .and_then(|n| u32::try_from(n).ok())
    };
    let int = |bits: u32| {
        let mut c = SourceColumn::new("integer");
        c.bits = Some(bits);
        c
    };
    let string = |length: Option<u32>| {
        let mut c = SourceColumn::new("string");
        c.length = length;
        c
    };
    Some(match class {
        "AutoField" | "BigAutoField" | "SmallAutoField" => {
            let mut c = int(match class {
                "BigAutoField" => 64,
                "SmallAutoField" => 16,
                _ => 32,
            });
            c.identity = true;
            c
        }
        "IntegerField" | "PositiveIntegerField" => int(32),
        "BigIntegerField" | "PositiveBigIntegerField" => int(64),
        "SmallIntegerField" | "PositiveSmallIntegerField" => int(16),
        "CharField" => string(len()),
        "EmailField" => string(len().or(Some(254))),
        "URLField" => string(len().or(Some(200))),
        "SlugField" => string(len().or(Some(50))),
        "TextField" => string(None),
        "DecimalField" => {
            let mut c = SourceColumn::new("decimal");
            let n = |k: &str| {
                call.kwarg(k)
                    .and_then(Py::as_int)
                    .and_then(|n| u32::try_from(n).ok())
            };
            c.precision = n("max_digits");
            c.scale = n("decimal_places");
            c
        }
        "FloatField" => SourceColumn::new("float"),
        "BooleanField" => SourceColumn::new("boolean"),
        "DateField" => SourceColumn::new("date"),
        "TimeField" => SourceColumn::new("time"),
        "DateTimeField" => SourceColumn::new("datetime"),
        "UUIDField" => SourceColumn::new("uuid"),
        "JSONField" => SourceColumn::new("json"),
        "BinaryField" => {
            let mut c = SourceColumn::new("binary");
            c.length = len();
            c
        }
        _ => return None,
    })
}

fn default_of(v: &Py) -> Option<SourceDefault> {
    match v {
        Py::Bool(b) => Some(SourceDefault::Bool { value: *b }),
        Py::Int(i) => Some(SourceDefault::Int { value: *i }),
        Py::Float(f) => Some(SourceDefault::Float { value: *f }),
        Py::Str(s) => Some(SourceDefault::Str { value: s.clone() }),
        _ => None,
    }
}

struct Walk<'a> {
    file: &'a PyFile,
    app: String,
    models: Vec<Model>,
    diagnostics: Vec<Diagnostic>,
}

pub fn walk(file: &PyFile) -> (Vec<Model>, Vec<Diagnostic>) {
    let mut w = Walk {
        file,
        app: app_label(&file.path),
        models: Vec::new(),
        diagnostics: Vec::new(),
    };
    let Some(tree) = pyast::parse(&file.text) else {
        w.diagnostics.push(diag(
            crate::codes::BAD_PYTHON,
            "the file could not be parsed as Python".into(),
            &file.path,
            1,
        ));
        return (w.models, w.diagnostics);
    };
    let root = tree.root_node();
    for l in pyast::error_lines(root) {
        w.diagnostics.push(diag(
            crate::codes::BAD_PYTHON,
            "syntax error; models around it may be missing".into(),
            &file.path,
            l,
        ));
    }
    for n in children(root) {
        let n = if n.kind() == "decorated_definition" {
            n.child_by_field_name("definition").unwrap_or(n)
        } else {
            n
        };
        if n.kind() == "class_definition" {
            w.class(n);
        }
    }
    (w.models, w.diagnostics)
}

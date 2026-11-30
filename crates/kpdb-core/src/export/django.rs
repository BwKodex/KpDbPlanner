//! Django export: one generated `models.py` per app. Whole-file ownership;
//! migrations are never written (ADR 0003). Every model and field carries a
//! `kpdb:<id>` marker comment so renames survive.

use std::collections::{BTreeMap, HashMap};

use crate::diagnostic::code;
use indexmap::IndexMap;

use crate::model::{Field, Group, Literal, ObjectKind, Table, View};
use crate::{Diagnostic, Project, Severity};

/// The generated files (path relative to the output folder) and nothing else:
/// the caller does the I/O.
#[derive(Debug, Default)]
pub struct Export {
    pub files: Vec<(String, String)>,
    /// Notes and warnings: unsupported Objects, dropped features, renames.
    pub diagnostics: Vec<Diagnostic>,
}

struct Gen<'a> {
    project: &'a Project,
    diags: Vec<Diagnostic>,
    /// App label of each Group Id (mapped or inherited from an ancestor).
    group_app: HashMap<String, String>,
    default_app: String,
    /// The targeted Django version, (major, minor).
    version: (u32, u32),
    /// Features left out because the targeted version lacks them, with the
    /// Ids that used them; keyed by index into `GATED`.
    gated: BTreeMap<usize, Vec<String>>,
}

const DEFAULT_VERSION: &str = "5.2";
/// The oldest Django version the export supports.
const MIN_VERSION: (u32, u32) = (3, 2);

/// Version-limited features: (minimum version, what is left out).
const GATED: [((u32, u32), &str); 4] = [
    ((4, 2), "comments on {n} field(s) are not exported"),
    (
        (4, 2),
        "db_table_comment is omitted for {n} table(s); the comment stays in the docstring",
    ),
    ((5, 0), "db_default is omitted for {n} field(s)"),
    (
        (5, 2),
        "the composite primary key of {n} table(s) is exported as a unique constraint, and Django will assume an `id` column",
    ),
];
const GATE_FIELD_COMMENT: usize = 0;
const GATE_TABLE_COMMENT: usize = 1;
const GATE_DB_DEFAULT: usize = 2;
const GATE_COMPOSITE_PK: usize = 3;

fn parse_version(s: &str) -> Option<(u32, u32)> {
    let mut parts = s.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next()?.parse().ok()?;
    parts
        .all(|p| p.parse::<u32>().is_ok())
        .then_some((major, minor))
}

impl Gen<'_> {
    /// Whether the targeted version has `gate`'s feature; when it does not,
    /// the use is recorded for the report.
    fn allows(&mut self, gate: usize, id: &str) -> bool {
        if self.version >= GATED[gate].0 {
            return true;
        }
        self.gated.entry(gate).or_default().push(id.to_string());
        false
    }
}

/// Group Id to app label, inheriting down the Group tree.
fn map_apps(
    groups: &IndexMap<String, Group>,
    apps: &IndexMap<String, String>,
    inherited: Option<&str>,
    out: &mut HashMap<String, String>,
) {
    for (id, g) in groups {
        let app = apps.get(id).map(String::as_str).or(inherited);
        if let Some(a) = app {
            out.insert(id.clone(), a.to_string());
        }
        map_apps(&g.groups, apps, app, out);
    }
}

impl Gen<'_> {
    fn warn(&mut self, code: &'static str, id: &str, message: String) {
        self.diags.push(Diagnostic {
            severity: Severity::Warning,
            code,
            message,
            file: Some(self.project.file.clone()),
            line: None,
            id_path: Some(id.to_string()),
        });
    }
}

/// The db names a generated `models.py` holds, found through the `kpdb:`
/// markers, in file order: `(marker id, db name)`. A table's marker id is its
/// Id; a field's is `table.field`.
fn marked_db_names(source: &str) -> Vec<(String, String)> {
    /// The Python string literal that follows `key` on `line`.
    fn literal_after(line: &str, key: &str) -> Option<String> {
        let rest = &line[line.find(key)? + key.len()..];
        let mut chars = rest.strip_prefix('"')?.chars();
        let mut out = String::new();
        while let Some(c) = chars.next() {
            match c {
                '"' => return Some(out),
                '\\' => match chars.next()? {
                    'n' => out.push('\n'),
                    'r' => out.push('\r'),
                    't' => out.push('\t'),
                    other => out.push(other),
                },
                c => out.push(c),
            }
        }
        None
    }
    let mut out = Vec::new();
    let mut class: Option<String> = None;
    for line in source.lines() {
        let marker = line
            .rfind("# kpdb:")
            .map(|i| line[i + "# kpdb:".len()..].trim().to_string());
        if line.starts_with("class ") {
            class = marker;
        } else if let (Some(id), Some(name)) = (marker, literal_after(line, "db_column=")) {
            out.push((id, name));
        } else if let (Some(id), Some(name)) = (
            class.as_ref(),
            literal_after(line.trim_start(), "db_table = "),
        ) {
            out.push((id.clone(), name));
        }
    }
    out
}

/// Db-name changes between earlier generated files and the new ones, matched
/// by marker id: each is reported as renamed old to new. No migration is
/// written, so this is the user's cue to write or generate one.
pub fn renames(old: &[String], new: &[(String, String)], project_file: &str) -> Vec<Diagnostic> {
    let before: HashMap<String, String> = old.iter().flat_map(|s| marked_db_names(s)).collect();
    let mut out = Vec::new();
    for (id, name) in new.iter().flat_map(|(_, s)| marked_db_names(s)) {
        let Some(was) = before.get(&id).filter(|w| **w != name) else {
            continue;
        };
        let what = if id.contains('.') { "field" } else { "table" };
        out.push(Diagnostic {
            severity: Severity::Warning,
            code: code::DJANGO_RENAMED,
            message: format!(
                "{what} `{id}` renamed from `{was}` to `{name}`; no migration is written"
            ),
            file: Some(project_file.to_string()),
            line: None,
            id_path: Some(id),
        });
    }
    out
}

const HEADER: &str = "# Generated by `kpdb export django`. Do not edit: changes are overwritten by the next export.\n# Each model and field carries a `kpdb:<id>` marker comment; keep them.\nfrom django.db import models\n";

const DEFAULT_APP: &str = "core";

pub fn generate(project: &Project) -> Export {
    let m = &project.manifest;
    let cfg = m.targets.django.as_ref();
    let mut group_app = HashMap::new();
    if let Some(c) = cfg {
        map_apps(&m.groups, &c.apps, None, &mut group_app);
    }
    let version_text = cfg
        .and_then(|c| c.framework_version.as_deref())
        .unwrap_or(DEFAULT_VERSION);
    let version = match parse_version(version_text).filter(|v| *v >= MIN_VERSION) {
        Some(v) => v,
        None => {
            return Export {
                files: Vec::new(),
                diagnostics: vec![Diagnostic {
                    severity: Severity::Error,
                    code: code::DJANGO_BAD_VERSION,
                    message: format!("`{version_text}` is not a supported Django framework_version (use `major.minor`, {}.{} or newer)", MIN_VERSION.0, MIN_VERSION.1),
                    file: Some(project.file.clone()),
                    line: None,
                    id_path: None,
                }],
            };
        }
    };
    let mut unmapped = Vec::new();
    if let Some(c) = cfg {
        let mut known = HashMap::new();
        map_apps(&m.groups, &IndexMap::new(), Some(""), &mut known);
        for id in c.apps.keys().filter(|id| !known.contains_key(*id)) {
            unmapped.push(Diagnostic {
                severity: Severity::Warning,
                code: code::DJANGO_UNKNOWN_APP_GROUP,
                message: format!(
                    "[targets.django.apps] maps `{id}`, which is not a Group; the mapping is ignored"
                ),
                file: Some(project.file.clone()),
                line: None,
                id_path: Some(id.clone()),
            });
        }
    }
    let mut g = Gen {
        project,
        diags: unmapped,
        version,
        gated: BTreeMap::new(),
        group_app,
        default_app: cfg
            .and_then(|c| c.default_app.clone())
            .unwrap_or_else(|| DEFAULT_APP.to_string()),
    };
    let mut apps: BTreeMap<String, Vec<(String, String)>> = BTreeMap::new();
    let mut ids: Vec<&String> = m.tables.keys().chain(m.views.keys()).collect();
    ids.sort();
    for id in ids {
        let (block, app) = match m.tables.get(id) {
            Some(t) => {
                let app = g.app_of(id);
                (g.model_block(id, t, &app), app)
            }
            None => (g.view_block(id, &m.views[id]), g.app_of(id)),
        };
        apps.entry(app).or_default().push((id.clone(), block));
    }
    for (kind, ids) in [
        ("procedure", m.ids(ObjectKind::Procedure)),
        ("trigger", m.ids(ObjectKind::Trigger)),
        ("sequence", m.ids(ObjectKind::Sequence)),
    ] {
        let mut ids = ids;
        ids.sort();
        for id in ids {
            g.warn(
                code::DJANGO_UNSUPPORTED_OBJECT,
                id,
                format!("{kind} `{id}` is not supported by Django and was not exported"),
            );
        }
    }
    for (gate, ids) in std::mem::take(&mut g.gated) {
        let (min, what) = GATED[gate];
        let what = what.replace("{n}", &ids.len().to_string());
        g.diags.push(Diagnostic {
            severity: Severity::Warning,
            code: code::DJANGO_VERSION_LIMIT,
            message: format!(
                "framework_version {version_text} predates Django {}.{}: {what} ({})",
                min.0,
                min.1,
                ids.join(", ")
            ),
            file: Some(project.file.clone()),
            line: None,
            id_path: None,
        });
    }
    let files = apps
        .into_iter()
        .map(|(app, blocks)| {
            let mut out = String::from(HEADER);
            for (_, b) in blocks {
                out.push_str("\n\n");
                out.push_str(&b);
            }
            (format!("{app}/models.py"), out)
        })
        .collect();
    Export {
        files,
        diagnostics: g.diags,
    }
}

/// An Id as a Python attribute name.
fn attr_name(id: &str) -> String {
    id.replace('-', "_")
}

/// An Id as a Python class name.
fn class_name(id: &str) -> String {
    id.split(['_', '-'])
        .filter(|p| !p.is_empty())
        .map(|p| {
            let mut c = p.chars();
            c.next()
                .map(|f| f.to_ascii_uppercase().to_string() + c.as_str())
                .unwrap_or_default()
        })
        .collect()
}

/// A Python string literal (double-quoted).
fn py_str(s: &str) -> String {
    let mut out = String::from('"');
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\x{:02x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn py_literal(l: &Literal) -> String {
    match l {
        Literal::Bool(true) => "True".into(),
        Literal::Bool(false) => "False".into(),
        Literal::Int(i) => i.to_string(),
        Literal::Float(f) => format!("{f:?}"),
        Literal::Str(s) => py_str(s),
    }
}

/// The Django Field class and its type-specific arguments.
fn field_class(f: &Field, is_pk: bool) -> (&'static str, Vec<String>) {
    let bits = f.bits.unwrap_or(32);
    let unsigned = f.unsigned == Some(true);
    match f.ty.as_str() {
        "integer" if f.identity && is_pk => (
            match bits {
                64 => "BigAutoField",
                8 | 16 => "SmallAutoField",
                _ => "AutoField",
            },
            vec![],
        ),
        "integer" => (
            match (bits, unsigned) {
                (64, false) => "BigIntegerField",
                (64, true) => "PositiveBigIntegerField",
                (8 | 16, false) => "SmallIntegerField",
                (8 | 16, true) => "PositiveSmallIntegerField",
                (_, false) => "IntegerField",
                (_, true) => "PositiveIntegerField",
            },
            vec![],
        ),
        "decimal" => (
            "DecimalField",
            vec![
                format!("max_digits={}", f.precision.unwrap_or(18)),
                format!("decimal_places={}", f.scale.unwrap_or(0)),
            ],
        ),
        "float" => ("FloatField", vec![]),
        "string" => match f.length {
            Some(n) => ("CharField", vec![format!("max_length={n}")]),
            None => ("TextField", vec![]),
        },
        "binary" => (
            "BinaryField",
            f.length.map_or(vec![], |n| vec![format!("max_length={n}")]),
        ),
        "date" => ("DateField", vec![]),
        "time" => ("TimeField", vec![]),
        "datetime" => ("DateTimeField", vec![]),
        "uuid" => ("UUIDField", vec![]),
        "json" => ("JSONField", vec![]),
        "boolean" => ("BooleanField", vec![]),
        "enum" => ("CharField", vec![]),
        _ => ("TextField", vec![]),
    }
}

/// A class docstring for a comment, indented as a class body line; empty
/// when there is no comment.
fn docstring(comment: Option<&str>) -> String {
    let Some(c) = comment else {
        return String::new();
    };
    let body = c.replace('\\', "\\\\").replace('"', "\\\"");
    let mut lines = body.lines();
    let mut out = format!("    \"\"\"{}", lines.next().unwrap_or(""));
    for l in lines {
        out.push('\n');
        if !l.is_empty() {
            out.push_str("    ");
        }
        out.push_str(l);
    }
    out.push_str("\"\"\"\n");
    out
}

/// `verbose_name` and its plural, for a display name; Django's own plural
/// guess ("Notess") is wrong for most display names.
fn verbose_names(display: Option<&str>) -> String {
    display.map_or(String::new(), |d| {
        format!(
            "        verbose_name = {0}\n        verbose_name_plural = {0}\n",
            py_str(d)
        )
    })
}

/// A Python list of attribute-name strings for Field Ids.
fn attr_list(fields: &[String]) -> String {
    let items: Vec<String> = fields.iter().map(|f| py_str(&attr_name(f))).collect();
    format!("[{}]", items.join(", "))
}

impl Gen<'_> {
    /// A view is an unmanaged model over the view's db name.
    fn view_block(&mut self, id: &str, v: &View) -> String {
        self.warn(
            code::DJANGO_VIEW_NO_COLUMNS,
            id,
            format!("view `{id}` has no column list in the Project; its unmanaged model has no fields, so Django will assume an `id` column"),
        );
        format!(
            "class {}(models.Model):  # kpdb:{id}\n{}\n    class Meta:\n        managed = False\n        db_table = {}\n{}",
            class_name(id),
            docstring(v.comment.as_deref()),
            py_str(v.db_name.as_deref().unwrap_or(id)),
            verbose_names(v.display_name.as_deref())
        )
    }

    fn model_block(&mut self, id: &str, t: &Table, app: &str) -> String {
        let mut out = format!("class {}(models.Model):  # kpdb:{id}\n", class_name(id));
        out.push_str(&docstring(t.comment.as_deref()));
        let fks = self.fk_columns(app, id, t);
        for (fid, f) in &t.fields {
            out.push_str(&field_line(self, id, fid, f, &t.primary_key, fks.get(fid)));
            out.push('\n');
        }
        match t.primary_key.len() {
            0 => self.warn(
                code::DJANGO_NO_PRIMARY_KEY,
                id,
                format!(
                    "table `{id}` has no primary key; Django will assume an `id` column that does not exist"
                ),
            ),
            1 => {}
            _ if self.allows(GATE_COMPOSITE_PK, id) => {
                let cols: Vec<String> =
                    t.primary_key.iter().map(|f| py_str(&attr_name(f))).collect();
                out.push_str(&format!(
                    "    pk = models.CompositePrimaryKey({})\n",
                    cols.join(", ")
                ));
            }
            _ => {}
        }
        out.push_str("\n    class Meta:\n");
        out.push_str(&format!(
            "        db_table = {}\n",
            py_str(t.db_name.as_deref().unwrap_or(id))
        ));
        if let Some(c) = &t.comment {
            if self.allows(GATE_TABLE_COMMENT, id) {
                out.push_str(&format!("        db_table_comment = {}\n", py_str(c)));
            }
        }
        out.push_str(&verbose_names(t.display_name.as_deref()));
        let table_db = t.db_name.as_deref().unwrap_or(id).replace('-', "_");
        let name = |cid: &str, db: &Option<String>| {
            py_str(
                &db.clone()
                    .unwrap_or_else(|| format!("{table_db}_{}", cid.replace('-', "_"))),
            )
        };
        let indexes: Vec<String> = t
            .indexes
            .iter()
            .filter(|(_, ix)| !ix.unique)
            .map(|(cid, ix)| {
                format!(
                    "models.Index(fields={}, name={})",
                    attr_list(&ix.fields),
                    name(cid, &ix.db_name)
                )
            })
            .collect();
        let mut constraints: Vec<String> = t
            .unique
            .iter()
            .map(|(cid, u)| (cid, &u.fields, &u.db_name))
            .chain(
                t.indexes
                    .iter()
                    .filter(|(_, ix)| ix.unique)
                    .map(|(cid, ix)| (cid, &ix.fields, &ix.db_name)),
            )
            .map(|(cid, fields, db)| {
                format!(
                    "models.UniqueConstraint(fields={}, name={})",
                    attr_list(fields),
                    name(cid, db)
                )
            })
            .collect();
        if t.primary_key.len() > 1 && self.version < GATED[GATE_COMPOSITE_PK].0 {
            constraints.insert(
                0,
                format!(
                    "models.UniqueConstraint(fields={}, name={})",
                    attr_list(&t.primary_key),
                    name("pk", &None)
                ),
            );
        }
        for (cid, c) in &t.checks {
            // `condition` replaced `check` in Django 5.1.
            let kw = if self.version >= (5, 1) {
                "condition"
            } else {
                "check"
            };
            constraints.push(format!(
                "models.CheckConstraint({kw}=models.Q(models.expressions.RawSQL({}, [], output_field=models.BooleanField())), name={})",
                py_str(&c.expression),
                name(cid, &c.db_name)
            ));
        }
        for (key, items) in [("indexes", indexes), ("constraints", constraints)] {
            if !items.is_empty() {
                out.push_str(&format!("        {key} = [\n"));
                for i in items {
                    out.push_str(&format!("            {i},\n"));
                }
                out.push_str("        ]\n");
            }
        }
        out
    }
}

/// A single-column foreign key as a Django `ForeignKey`.
struct FkCol {
    target: String,
    on_delete: &'static str,
    to_field: Option<String>,
    /// Several keys of the table point at the same target.
    shared_target: bool,
}

impl Gen<'_> {
    /// The foreign keys of `t` Django can express, keyed by their Field Id.
    fn fk_columns(&mut self, app: &str, tid: &str, t: &Table) -> HashMap<String, FkCol> {
        let tables = &self.project.manifest.tables;
        let mut out: HashMap<String, FkCol> = HashMap::new();
        let mut warnings = Vec::new();
        for (kid, fk) in &t.foreign_keys {
            let path = format!("{tid}.{kid}");
            if let Some(a) = fk.on_update.as_deref().filter(|a| *a != "no_action") {
                warnings.push((
                    code::DJANGO_UNSUPPORTED_FK,
                    path.clone(),
                    format!(
                        "foreign key `{kid}`: on_update `{a}` has no Django equivalent and is ignored"
                    ),
                ));
            }
            let Some(target) = tables.get(&fk.references) else {
                continue;
            };
            if fk.fields.len() != 1 {
                warnings.push((
                    code::DJANGO_UNSUPPORTED_KEY,
                    path,
                    format!("foreign key `{kid}` spans several columns, which Django cannot express; its columns are exported as plain fields"),
                ));
                continue;
            }
            let to_field = match fk.references_fields.as_slice() {
                [] if target.primary_key.len() == 1 => None,
                [f] if target.primary_key == [f.clone()] => None,
                [f] => Some(attr_name(f)),
                _ => {
                    warnings.push((
                        code::DJANGO_UNSUPPORTED_KEY,
                        path,
                        format!("foreign key `{kid}` references a table without a single-column primary key, which Django cannot express; its column is exported as a plain field"),
                    ));
                    continue;
                }
            };
            out.insert(
                fk.fields[0].clone(),
                FkCol {
                    target: self.model_ref(app, &fk.references),
                    on_delete: match fk.on_delete.as_deref() {
                        Some("cascade") => "CASCADE",
                        Some("restrict") => "RESTRICT",
                        Some("set_null") => "SET_NULL",
                        Some("set_default") => "SET_DEFAULT",
                        _ => "DO_NOTHING",
                    },
                    to_field,
                    shared_target: false,
                },
            );
        }
        let targets: Vec<String> = out.values().map(|c| c.target.clone()).collect();
        for c in out.values_mut() {
            c.shared_target = targets.iter().filter(|t| **t == c.target).count() > 1;
        }
        for (c, id, msg) in warnings {
            self.warn(c, &id, msg);
        }
        out
    }

    /// The Django model reference for a Table Id.
    fn model_ref(&self, from_app: &str, tid: &str) -> String {
        let app = self.app_of(tid);
        if app == from_app {
            class_name(tid)
        } else {
            format!("{app}.{}", class_name(tid))
        }
    }

    /// The app an Object is exported into, by its Group.
    fn app_of(&self, id: &str) -> String {
        let m = &self.project.manifest;
        let group = m
            .tables
            .get(id)
            .map(|t| &t.group)
            .or_else(|| m.views.get(id).map(|v| &v.group))
            .and_then(Option::as_ref);
        group
            .and_then(|g| self.group_app.get(g))
            .unwrap_or(&self.default_app)
            .clone()
    }
}

fn field_line(
    gen: &mut Gen,
    tid: &str,
    fid: &str,
    f: &Field,
    pk: &[String],
    fk: Option<&FkCol>,
) -> String {
    let is_pk = pk.len() == 1 && pk[0] == fid;
    let (class, mut args, attr) = match fk {
        Some(c) => {
            let mut a = vec![
                py_str(&c.target),
                format!("on_delete=models.{}", c.on_delete),
            ];
            if let Some(tf) = &c.to_field {
                a.push(format!("to_field={}", py_str(tf)));
            }
            if c.shared_target {
                a.push("related_name=\"+\"".into());
            }
            let attr = attr_name(fid);
            let attr = attr
                .strip_suffix("_id")
                .filter(|s| !s.is_empty())
                .map_or(attr.clone(), String::from);
            ("ForeignKey", a, attr)
        }
        None => {
            let (c, mut a) = field_class(f, is_pk);
            if let Some(e) = f
                .enum_ref
                .as_ref()
                .filter(|_| f.ty == "enum")
                .and_then(|e| gen.project.manifest.enums.get(e))
            {
                let values: Vec<(&str, &str)> = e
                    .values
                    .iter()
                    .map(|(k, v)| {
                        (
                            v.value.as_deref().unwrap_or(k),
                            v.display_name.as_deref().unwrap_or(k),
                        )
                    })
                    .collect();
                let width = values.iter().map(|(v, _)| v.chars().count()).max();
                a.push(format!("max_length={}", width.unwrap_or(1).max(1)));
                let choices: Vec<String> = values
                    .iter()
                    .map(|(v, l)| format!("({}, {})", py_str(v), py_str(l)))
                    .collect();
                a.push(format!("choices=[{}]", choices.join(", ")));
            }
            (c, a, attr_name(fid))
        }
    };
    if is_pk {
        args.push("primary_key=True".into());
    }
    if f.nullable {
        args.push("null=True".into());
    }
    if let Some(d) = &f.default {
        if let Some(v) = &d.value {
            args.push(format!("default={}", py_literal(v)));
        } else if let Some(e) = &d.expression {
            if gen.allows(GATE_DB_DEFAULT, &format!("{tid}.{fid}")) {
                args.push(format!(
                    "db_default=models.expressions.RawSQL({}, [])",
                    py_str(e)
                ));
            }
        }
    }
    if let Some(d) = &f.display_name {
        args.push(format!("verbose_name={}", py_str(d)));
    }
    if let Some(c) = &f.comment {
        if gen.allows(GATE_FIELD_COMMENT, &format!("{tid}.{fid}")) {
            args.push(format!("db_comment={}", py_str(c)));
        }
    }
    args.push(format!(
        "db_column={}",
        py_str(f.db_name.as_deref().unwrap_or(fid))
    ));
    format!(
        "    {attr} = models.{class}({})  # kpdb:{tid}.{fid}",
        args.join(", ")
    )
}

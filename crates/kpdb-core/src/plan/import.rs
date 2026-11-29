//! Planning an import: turn what a dialect reader found ([`ReadResult`])
//! into a [`Plan`] against the current Project. Knows the Project's rules
//! (Ids, Groups, what a Field can hold) and nothing about SQL.
//!
//! Rules (ADR 0004 and the spec):
//! * an Object's Id is the lowercase snake slug of its db name; it is
//!   prefixed with the slug of its schema only when the plain Id collides,
//!   either within the import or with an Id the Project already uses;
//! * each database schema becomes a top-level Group (an existing top-level
//!   Group with that Id is reused); an Object without a schema goes to the
//!   root;
//! * every Object records its `source` (Source name, dialect, schema, db
//!   name);
//! * include and exclude filters of the Source limit what is imported.

use std::collections::{BTreeMap, BTreeSet};

use crate::baseline::Baseline;
use crate::command::slugify;
use crate::diagnostic::{Diagnostic, Severity};
use crate::import::codes;
use crate::import::model::*;
use crate::import::ReadResult;
use crate::model::{Literal, SourceConfig};
use crate::project::Project;

use super::*;

/// Whether `pattern` matches (case-insensitive; `*` any run, `?` one char).
pub fn glob_matches(pattern: &str, text: &str) -> bool {
    fn go(p: &[char], t: &[char]) -> bool {
        match p.split_first() {
            None => t.is_empty(),
            Some(('*', rest)) => (0..=t.len()).any(|i| go(rest, &t[i..])),
            Some(('?', rest)) => !t.is_empty() && go(rest, &t[1..]),
            Some((c, rest)) => t.first() == Some(c) && go(rest, &t[1..]),
        }
    }
    let p: Vec<char> = pattern.to_lowercase().chars().collect();
    let t: Vec<char> = text.to_lowercase().chars().collect();
    go(&p, &t)
}

/// Whether the Source's filters let `name` through.
pub fn passes_filters(cfg: &SourceConfig, name: &QualName) -> bool {
    let hit = |p: &String| {
        if p.contains('.') {
            glob_matches(p, &name.display())
        } else {
            glob_matches(p, &name.name)
        }
    };
    (cfg.include.is_empty() || cfg.include.iter().any(hit)) && !cfg.exclude.iter().any(hit)
}

fn warn(code: &'static str, message: String, id_path: Option<String>) -> Diagnostic {
    Diagnostic {
        severity: Severity::Warning,
        code,
        message,
        file: None,
        line: None,
        id_path,
    }
}

/// Ids in use: Objects and Groups share one namespace.
fn taken_ids(project: &Project) -> BTreeSet<String> {
    fn groups(g: &indexmap::IndexMap<String, crate::model::Group>, out: &mut BTreeSet<String>) {
        for (id, g) in g {
            out.insert(id.clone());
            groups(&g.groups, out);
        }
    }
    let mut out: BTreeSet<String> = project
        .manifest
        .objects()
        .into_iter()
        .map(|(i, _)| i.to_string())
        .collect();
    groups(&project.manifest.groups, &mut out);
    out
}

fn unique(taken: &BTreeSet<String>, base: &str) -> String {
    let mut id = base.to_string();
    let mut n = 2;
    while taken.contains(&id) {
        id = format!("{base}_{n}");
        n += 1;
    }
    id
}

/// Objects of this Source already in the Project: (schema, db name).
fn already_imported(project: &Project, source: &str) -> BTreeSet<(Option<String>, String)> {
    let m = &project.manifest;
    let mut out = BTreeSet::new();
    let mut add = |s: &Option<crate::model::ObjectSource>, db: &Option<String>| {
        if let Some(s) = s.as_ref().filter(|s| s.source.as_deref() == Some(source)) {
            let name = s.db_name.clone().or_else(|| db.clone());
            if let Some(n) = name {
                out.insert((s.schema.clone(), n));
            }
        }
    };
    for t in m.tables.values() {
        add(&t.source, &t.db_name);
    }
    for v in m.views.values() {
        add(&v.source, &v.db_name);
    }
    for e in m.enums.values() {
        add(&e.source, &e.db_name);
    }
    for q in m.sequences.values() {
        add(&q.source, &q.db_name);
    }
    out
}

fn kind_rank(b: &ObjectBody) -> u8 {
    match b {
        ObjectBody::Enum { .. } => 0,
        ObjectBody::Sequence { .. } => 1,
        ObjectBody::Table(_) => 2,
        ObjectBody::View(_) => 3,
    }
}

/// Build the Plan that imports `read` as Source `source` into `project`.
/// `baseline` is the Source's existing Baseline, if any: Ids it lists are
/// reused for the same Objects.
pub fn plan(
    project: &Project,
    source: &str,
    cfg: &SourceConfig,
    read: ReadResult,
    baseline: Option<&Baseline>,
) -> Plan {
    let mut diagnostics = read.diagnostics;
    let mut next = baseline
        .cloned()
        .unwrap_or_else(|| Baseline::new(source, &cfg.dialect));
    next.dialect = cfg.dialect.clone();

    // Filters, then what the Project already has from this Source.
    let have = already_imported(project, source);
    let mut skipped = 0usize;
    let mut objects: Vec<SourceObject> = read
        .model
        .objects
        .into_iter()
        .filter(|o| passes_filters(cfg, &o.name))
        .filter(|o| {
            let known = have.contains(&(o.name.schema.clone(), o.name.name.clone()));
            skipped += usize::from(known);
            !known
        })
        .collect();
    if skipped > 0 {
        diagnostics.push(warn(
            codes::ALREADY_IMPORTED,
            format!(
                "{skipped} Objects of source `{source}` are already in the Project and were left untouched (merging a re-import is not available yet)"
            ),
            None,
        ));
    }
    objects.sort_by_key(|o| kind_rank(&o.body)); // stable: file order within a kind

    let mut taken = taken_ids(project);

    // Groups: one per schema, in order of first appearance.
    let mut changes: Vec<Change> = Vec::new();
    let mut group_of: BTreeMap<String, String> = BTreeMap::new();
    let mut schemas: Vec<&String> = Vec::new();
    for o in &objects {
        if let Some(s) = &o.name.schema {
            if !schemas.contains(&s) {
                schemas.push(s);
            }
        }
    }
    // Keep the order the schemas first appear in the files, not by kind.
    let read_order = |s: &&String| {
        objects
            .iter()
            .position(|o| o.name.schema.as_ref() == Some(*s))
    };
    schemas.sort_by_key(read_order);
    for schema in schemas {
        let want = slugify(schema);
        let reuse = next
            .groups
            .get(schema)
            .filter(|g| project.manifest.groups.contains_key(*g))
            .cloned()
            .or_else(|| {
                project
                    .manifest
                    .groups
                    .contains_key(&want)
                    .then(|| want.clone())
            });
        let gid = match reuse {
            Some(g) => g,
            None => {
                let id = if taken.contains(&want) {
                    unique(&taken, &format!("{want}_schema"))
                } else {
                    want
                };
                taken.insert(id.clone());
                changes.push(Change::AddGroup {
                    id: id.clone(),
                    parent: None,
                    display_name: Some(schema.clone()),
                });
                id
            }
        };
        next.groups.insert(schema.clone(), gid.clone());
        group_of.insert(schema.clone(), gid);
    }

    // Ids of Objects.
    let mut plain: BTreeMap<String, usize> = BTreeMap::new();
    for o in &objects {
        *plain.entry(slugify(&o.name.name)).or_default() += 1;
    }
    let mut ids: BTreeMap<QualName, String> = BTreeMap::new();
    for o in &objects {
        let reused = baseline
            .and_then(|b| {
                b.objects
                    .iter()
                    .find(|(_, bo)| bo.name == o.name && bo.body.kind_name() == o.body.kind_name())
                    .map(|(id, _)| id.clone())
            })
            .filter(|id| !taken.contains(id));
        let base = slugify(&o.name.name);
        let prefixed = || {
            o.name
                .schema
                .as_deref()
                .map(|s| format!("{}_{base}", slugify(s)))
        };
        let id = match reused {
            Some(id) => id,
            None if plain[&base] > 1 || taken.contains(&base) => {
                unique(&taken, &prefixed().unwrap_or_else(|| base.clone()))
            }
            None => base,
        };
        taken.insert(id.clone());
        ids.insert(o.name.clone(), id);
    }

    let kinds: BTreeMap<&QualName, &ObjectBody> =
        objects.iter().map(|o| (&o.name, &o.body)).collect();
    let mut cx = Cx {
        ids: &ids,
        kinds,
        diagnostics: &mut diagnostics,
    };
    for o in &objects {
        let id = ids[&o.name].clone();
        let group = o.name.schema.as_ref().map(|s| group_of[s].clone());
        let body = cx.body(&id, o);
        changes.push(Change::AddObject(Box::new(NewObject {
            id: id.clone(),
            kind: o.body.kind_name().to_string(),
            group,
            db_name: o.name.name.clone(),
            comment: o.comment.clone(),
            source: Some(SourceRef {
                source: source.to_string(),
                dialect: cfg.dialect.clone(),
                schema: o.name.schema.clone(),
                db_name: o.name.name.clone(),
            }),
            body,
        })));
        next.objects.insert(id, o.clone());
    }

    Plan {
        source: source.to_string(),
        dialect: cfg.dialect.clone(),
        changes,
        diagnostics,
        baseline: next,
    }
}

struct Cx<'a> {
    ids: &'a BTreeMap<QualName, String>,
    kinds: BTreeMap<&'a QualName, &'a ObjectBody>,
    diagnostics: &'a mut Vec<Diagnostic>,
}

impl Cx<'_> {
    fn body(&mut self, id: &str, o: &SourceObject) -> NewBody {
        match &o.body {
            ObjectBody::Table(t) => NewBody::Table(self.table(id, t)),
            ObjectBody::View(v) => NewBody::View {
                definition: v.definition.clone(),
                depends_on: v
                    .depends_on
                    .iter()
                    .filter(|d| {
                        matches!(
                            self.kinds.get(d),
                            Some(ObjectBody::Table(_) | ObjectBody::View(_))
                        )
                    })
                    .filter_map(|d| self.ids.get(d))
                    .filter(|d| d.as_str() != id)
                    .cloned()
                    .collect(),
            },
            ObjectBody::Enum { values } => NewBody::Enum {
                values: values.clone(),
            },
            ObjectBody::Sequence {
                start,
                increment,
                min_value,
                max_value,
                cycle,
            } => NewBody::Sequence {
                start: *start,
                increment: *increment,
                min_value: *min_value,
                max_value: *max_value,
                cycle: *cycle,
            },
        }
    }

    fn id_of(&self, name: &QualName, want_enum: bool, want_seq: bool) -> Option<String> {
        let ok = match self.kinds.get(name)? {
            ObjectBody::Enum { .. } => want_enum,
            ObjectBody::Sequence { .. } => want_seq,
            _ => false,
        };
        ok.then(|| self.ids.get(name).cloned()).flatten()
    }

    fn table(&mut self, tid: &str, t: &SourceTable) -> NewTable {
        let mut field_ids: BTreeMap<&str, String> = BTreeMap::new();
        let mut used: BTreeSet<String> = BTreeSet::new();
        let mut fields = Vec::new();
        for (name, c) in &t.columns {
            let fid = unique(&used, &slugify(name));
            used.insert(fid.clone());
            field_ids.insert(name, fid.clone());
            fields.push(self.field(&fid, name, c));
        }
        let map = |cols: &[String]| -> Option<Vec<String>> {
            cols.iter()
                .map(|c| field_ids.get(c.as_str()).cloned())
                .collect()
        };
        let mut out = NewTable {
            fields,
            ..NewTable::default()
        };
        out.primary_key = map(&t.primary_key).unwrap_or_default();
        let mut cids: BTreeSet<String> = BTreeSet::new();
        let mut cid = |name: &Option<String>, prefix: &str, cols: &[String]| {
            let base = match name {
                Some(n) => slugify(n),
                None => slugify(&format!("{prefix}_{}", cols.join("_"))),
            };
            let id = unique(&cids, &base);
            cids.insert(id.clone());
            id
        };
        for u in &t.unique {
            let Some(fields) = map(&u.columns) else {
                self.bad_column(tid, "unique constraint");
                continue;
            };
            out.unique.push(NewKey {
                id: cid(&u.name, "uq", &u.columns),
                db_name: u.name.clone(),
                fields,
            });
        }
        for i in &t.indexes {
            let Some(fields) = map(&i.columns) else {
                self.bad_column(tid, "index");
                continue;
            };
            out.indexes.push(NewIndex {
                id: cid(&i.name, "ix", &i.columns),
                db_name: i.name.clone(),
                fields,
                unique: i.unique,
            });
        }
        for (n, c) in t.checks.iter().enumerate() {
            let id = cid(&c.name, "ck", &[(n + 1).to_string()]);
            out.checks.push(NewCheck {
                id,
                db_name: c.name.clone(),
                expression: c.expression.clone(),
            });
        }
        for f in &t.foreign_keys {
            let Some(fields) = map(&f.columns) else {
                self.bad_column(tid, "foreign key");
                continue;
            };
            let target = self
                .ids
                .get(&f.references)
                .filter(|_| matches!(self.kinds.get(&f.references), Some(ObjectBody::Table(_))));
            let Some(target) = target else {
                self.diagnostics.push(warn(
                    codes::FK_DROPPED,
                    format!(
                        "foreign key {} of `{tid}` points at `{}`, which is not imported; dropped",
                        f.name.as_deref().unwrap_or("(unnamed)"),
                        f.references.display()
                    ),
                    Some(tid.to_string()),
                ));
                continue;
            };
            let references_fields = if f.references_columns.is_empty() {
                Vec::new()
            } else {
                let Some(ObjectBody::Table(tt)) = self.kinds.get(&f.references) else {
                    continue;
                };
                // ids of the target's fields, derived the same way
                let mut tused: BTreeSet<String> = BTreeSet::new();
                let mut tmap: BTreeMap<&str, String> = BTreeMap::new();
                for name in tt.columns.keys() {
                    let id = unique(&tused, &slugify(name));
                    tused.insert(id.clone());
                    tmap.insert(name, id);
                }
                let mapped: Option<Vec<String>> = f
                    .references_columns
                    .iter()
                    .map(|c| tmap.get(c.as_str()).cloned())
                    .collect();
                match mapped {
                    Some(m) => m,
                    None => {
                        self.bad_column(tid, "foreign key");
                        continue;
                    }
                }
            };
            out.foreign_keys.push(NewForeignKey {
                id: cid(&f.name, "fk", &f.columns),
                db_name: f.name.clone(),
                fields,
                references: target.clone(),
                references_fields,
                on_delete: f.on_delete.clone(),
                on_update: f.on_update.clone(),
            });
        }
        out
    }

    fn bad_column(&mut self, tid: &str, what: &str) {
        self.diagnostics.push(warn(
            codes::UNKNOWN_REFERENCE,
            format!("a {what} of `{tid}` names a column the table does not have; dropped"),
            Some(tid.to_string()),
        ));
    }

    fn field(&mut self, fid: &str, db_name: &str, c: &SourceColumn) -> NewField {
        let mut ty = c.ty.clone();
        let mut native = c.native.clone();
        let mut enum_ref = None;
        if ty == "enum" {
            match c
                .user_type
                .as_ref()
                .and_then(|u| self.id_of(u, true, false))
            {
                Some(e) => enum_ref = Some(e),
                None => {
                    // the enum is not imported: keep the type as text
                    ty = "string".into();
                    native = c.user_type.as_ref().map(|u| u.name.clone());
                }
            }
        }
        let identity = c.identity && ty == "integer";
        let default = if identity {
            None
        } else {
            c.default.as_ref().map(|d| self.default(&ty, d))
        };
        NewField {
            id: fid.to_string(),
            db_name: db_name.to_string(),
            bits: c
                .bits
                .filter(|_| matches!(ty.as_str(), "integer" | "float")),
            length: c
                .length
                .filter(|_| matches!(ty.as_str(), "string" | "binary")),
            precision: c.precision.filter(|_| ty == "decimal"),
            scale: c.scale.filter(|_| ty == "decimal"),
            timezone: c
                .timezone
                .filter(|_| matches!(ty.as_str(), "time" | "datetime")),
            native: native.filter(|_| enum_ref.is_none()),
            enum_ref,
            nullable: c.nullable && !identity,
            identity,
            default,
            comment: c.comment.clone(),
            ty,
        }
    }

    fn default(&self, ty: &str, d: &SourceDefault) -> NewDefault {
        let fits = |ok: &[&str]| ok.contains(&ty);
        let expr = |e: String| NewDefault::Expression { expression: e };
        match d {
            SourceDefault::Bool { value } if fits(&["boolean"]) => NewDefault::Value {
                value: Literal::Bool(*value),
            },
            SourceDefault::Bool { value } => expr(value.to_string()),
            SourceDefault::Int { value } if fits(&["integer", "float", "decimal"]) => {
                NewDefault::Value {
                    value: Literal::Int(*value),
                }
            }
            SourceDefault::Int { value } => expr(value.to_string()),
            SourceDefault::Float { value } if fits(&["float", "decimal"]) => NewDefault::Value {
                value: Literal::Float(*value),
            },
            SourceDefault::Float { value } => expr(value.to_string()),
            SourceDefault::Str { value }
                if fits(&[
                    "string", "binary", "date", "time", "datetime", "uuid", "json", "enum",
                    "decimal",
                ]) =>
            {
                NewDefault::Value {
                    value: Literal::Str(value.clone()),
                }
            }
            SourceDefault::Str { value } => expr(format!("'{}'", value.replace('\'', "''"))),
            SourceDefault::Expression { text } => expr(text.clone()),
            SourceDefault::Sequence { name } => match self.id_of(name, false, true) {
                Some(sequence) => NewDefault::Sequence { sequence },
                None => expr(format!("nextval('{}'::regclass)", name.display())),
            },
        }
    }
}

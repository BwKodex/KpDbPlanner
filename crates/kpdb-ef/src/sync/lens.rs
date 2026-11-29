//! Both sides of a sync as comparable states.
//!
//! The Project is seen *through the code*: it is exported to EF files in
//! memory and those are read back like any other code. So the Project's
//! side holds exactly what EF can express, and anything only the Project
//! keeps (display names, native types without a Dialect, ...) can never show
//! up as a difference. Round-trip gaps of the importer (a unique constraint
//! reads as a unique index, a foreign key without `OnDelete` reads with the
//! convention's behaviour, enum value db strings are not read) hit both
//! sides equally and so cancel out; the few that would still misname an
//! element when a change is carried back are normalised here
//! ([`normalise`]).
//!
//! Both sides name their Objects and Fields by Id, found through `kpdb:`
//! markers, the Baseline's db names, or the Project's db names, in that
//! order.

use std::collections::{BTreeMap, BTreeSet};

use kpdb_core::command::slugify;
use kpdb_core::export::ef::pascal;
use kpdb_core::import::model::{ObjectBody, QualName};
use kpdb_core::merge::{state_of, ObjectState, Val};
use kpdb_core::model::SourceConfig;
use kpdb_core::plan::{import::plan_with, Change, Decisions, NewObject};
use kpdb_core::{Diagnostic, Project};

use crate::source::apply_field_ids;
use crate::{CsFile, EfRead};

/// The Dialect states are made under when `[targets.ef] dialect` is unset;
/// without it the export writes no Native types, so it never shows.
const DEFAULT_DIALECT: &str = "postgresql";

pub(crate) fn dialect_of(project: &Project) -> String {
    project
        .manifest
        .targets
        .ef
        .as_ref()
        .and_then(|e| e.dialect.clone())
        .unwrap_or_else(|| DEFAULT_DIALECT.to_string())
}

#[derive(Debug, Clone)]
pub(crate) struct LensObject {
    pub state: ObjectState,
    /// The Object as an import would create it (to add it to the Project).
    pub new: NewObject,
}

#[derive(Debug, Default)]
pub(crate) struct Lens {
    pub objects: BTreeMap<String, LensObject>,
    /// What reading reported (unmapped constructs and the like).
    pub diagnostics: Vec<Diagnostic>,
}

impl Lens {
    pub fn states(&self) -> BTreeMap<String, ObjectState> {
        self.objects
            .iter()
            .map(|(id, o)| (id.clone(), o.state.clone()))
            .collect()
    }
}

type Fields = BTreeMap<QualName, BTreeMap<String, String>>;

fn unique(taken: &BTreeSet<String>, base: &str) -> String {
    let mut id = base.to_string();
    let mut n = 2;
    while taken.contains(&id) {
        id = format!("{base}_{n}");
        n += 1;
    }
    id
}

fn empty_project() -> Project {
    kpdb_core::open_source("kpdb.toml", "format_version = 1\n")
        .project
        .expect("an empty Project opens")
}

/// Import what was read into an empty Project to get its Objects with Ids.
fn lens_of(ef: EfRead, ids: &BTreeMap<QualName, String>, fields: &Fields, dialect: &str) -> Lens {
    let cfg = SourceConfig {
        kind: crate::KIND.into(),
        dialect: dialect.into(),
        ..Default::default()
    };
    let decisions = Decisions {
        id_hints: ids.clone(),
        field_id_hints: fields.clone(),
        ..Default::default()
    };
    let EfRead {
        read,
        fields: marked_fields,
        keys,
        ..
    } = ef;
    let mut plan = plan_with(&empty_project(), crate::KIND, &cfg, read, None, &decisions);
    apply_field_ids(&mut plan, &marked_fields, &keys);
    let mut lens = Lens {
        diagnostics: plan.diagnostics,
        ..Default::default()
    };
    for c in plan.changes {
        if let Change::AddObject(mut o) = c {
            o.source = None;
            lens.objects.insert(
                o.id.clone(),
                LensObject {
                    state: state_of(&o, dialect),
                    new: *o,
                },
            );
        }
    }
    lens
}

/// The generated files of the Project and what they read as.
pub(crate) struct ProjectSide {
    pub lens: Lens,
}

pub(crate) fn project_side(
    project: &Project,
    generated: &[kpdb_core::export::ef::GeneratedFile],
) -> ProjectSide {
    let files: Vec<CsFile> = generated
        .iter()
        .map(|f| CsFile {
            path: f.path.clone(),
            text: f.content.clone(),
        })
        .collect();
    let ef = crate::read_marked(&files);
    let ids: BTreeMap<QualName, String> = ef
        .marked
        .iter()
        .map(|m| (m.name.clone(), m.id.clone()))
        .collect();
    let mut fields: Fields = BTreeMap::new();
    for f in &ef.fields {
        fields
            .entry(f.table.clone())
            .or_default()
            .insert(f.column.clone(), f.id.clone());
    }
    let dialect = dialect_of(project);
    let mut lens = lens_of(ef, &ids, &fields, &dialect);
    lens.diagnostics.clear();
    normalise(&mut lens, Some(project), None);
    ProjectSide { lens }
}

fn table_of(state: &ObjectState) -> Option<&str> {
    match state.elements.get("")?.get("db_name")? {
        Val::Str(s) => Some(s),
        _ => None,
    }
}

/// The Id an element of `base` or `project` gives to column `col`.
fn field_with_db_name(state: Option<&ObjectState>, col: &str) -> Option<String> {
    state?.elements.iter().find_map(|(k, a)| {
        let fid = k.strip_prefix("field:")?;
        (a.get("db_name") == Some(&Val::Str(col.to_string()))).then(|| fid.to_string())
    })
}

/// What reading the code gave: the lens, and what the read could not map.
pub(crate) struct CodeSide {
    pub lens: Lens,
    /// Names of entities left unmapped (as the database sees them).
    pub unmapped: Vec<QualName>,
}

/// The code, read and given Ids.
pub(crate) fn code_side(
    files: &[CsFile],
    base: &BTreeMap<String, ObjectState>,
    project: &Lens,
    real: &Project,
) -> CodeSide {
    let ef = crate::read_marked(files);
    let unmapped = ef.unmapped.clone();
    let mut taken: BTreeSet<String> = base.keys().cloned().collect();
    taken.extend(project.objects.keys().cloned());
    let by_table = |states: Vec<(&String, &ObjectState)>| -> BTreeMap<String, String> {
        states
            .into_iter()
            .filter_map(|(id, st)| table_of(st).map(|t| (t.to_string(), id.clone())))
            .collect()
    };
    let in_base = by_table(base.iter().collect());
    let in_project = by_table(
        project
            .objects
            .iter()
            .map(|(id, o)| (id, &o.state))
            .collect(),
    );

    let mut ids: BTreeMap<QualName, String> = BTreeMap::new();
    let mut assigned: BTreeSet<String> = BTreeSet::new();
    let tables: Vec<QualName> = ef
        .read
        .model
        .objects
        .iter()
        .map(|o| o.name.clone())
        .collect();
    // Markers first, so a name match cannot take an Id a marker claims.
    for t in &tables {
        if let Some(m) = ef.marked.iter().find(|m| &m.name == t) {
            if assigned.insert(m.id.clone()) {
                ids.insert(t.clone(), m.id.clone());
            }
        }
    }
    for t in &tables {
        if ids.contains_key(t) {
            continue;
        }
        let found = [&in_base, &in_project]
            .iter()
            .filter_map(|m| m.get(&t.name))
            .find(|id| !assigned.contains(*id))
            .cloned();
        let id = found.unwrap_or_else(|| {
            let mut all = taken.clone();
            all.extend(assigned.iter().cloned());
            unique(&all, &slugify(&t.name))
        });
        assigned.insert(id.clone());
        ids.insert(t.clone(), id);
    }

    let mut fields: Fields = BTreeMap::new();
    for o in &ef.read.model.objects {
        let ObjectBody::Table(table) = &o.body else {
            continue;
        };
        let id = &ids[&o.name];
        let (b, p) = (base.get(id), project.objects.get(id).map(|o| &o.state));
        let marked: BTreeMap<&String, &String> = ef
            .fields
            .iter()
            .filter(|f| f.table == o.name)
            .map(|f| (&f.column, &f.id))
            .collect();
        let mut known: BTreeSet<String> = [b, p]
            .into_iter()
            .flatten()
            .flat_map(|s| s.elements.keys())
            .filter_map(|k| k.strip_prefix("field:").map(String::from))
            .collect();
        let mut out: BTreeMap<String, String> = BTreeMap::new();
        let mut used: BTreeSet<String> = BTreeSet::new();
        for col in table.columns.keys() {
            if let Some(m) = marked.get(col) {
                if used.insert((*m).clone()) {
                    out.insert(col.clone(), (*m).clone());
                }
            }
        }
        for col in table.columns.keys() {
            if out.contains_key(col) {
                continue;
            }
            let by_name = [b, p]
                .into_iter()
                .filter_map(|s| field_with_db_name(s, col))
                .find(|f| !used.contains(f));
            let fid = by_name.unwrap_or_else(|| {
                let mut all = known.clone();
                all.extend(used.iter().cloned());
                unique(&all, &slugify(col))
            });
            used.insert(fid.clone());
            known.insert(fid.clone());
            out.insert(col.clone(), fid);
        }
        fields.insert(o.name.clone(), out);
    }
    let mut lens = lens_of(ef, &ids, &fields, &dialect_of(real));
    normalise(&mut lens, Some(real), Some(base));
    CodeSide { lens, unmapped }
}

/// The element keys the Project and the Baseline already use for an
/// Object, so the code's reading of them can be given the same keys.
fn known_elements(
    real: Option<&Project>,
    base: Option<&BTreeMap<String, ObjectState>>,
    id: &str,
) -> Vec<(String, String)> {
    // (element key, db name)
    let mut out: Vec<(String, String)> = Vec::new();
    if let Some(t) = real.and_then(|p| p.manifest.tables.get(id)) {
        for (k, u) in &t.unique {
            out.push((
                format!("unique:{k}"),
                u.db_name.clone().unwrap_or_else(|| k.clone()),
            ));
        }
        for (k, i) in &t.indexes {
            out.push((
                format!("index:{k}"),
                i.db_name.clone().unwrap_or_else(|| k.clone()),
            ));
        }
    }
    if let Some(s) = base.and_then(|b| b.get(id)) {
        for (k, a) in &s.elements {
            if k.starts_with("unique:") || k.starts_with("index:") {
                let name = match a.get("db_name") {
                    Some(Val::Str(n)) => n.clone(),
                    _ => k.split_once(':').map(|x| x.1).unwrap_or("").to_string(),
                };
                out.push((k.clone(), name));
            }
        }
    }
    out
}

/// Give the elements of a lens the keys the Project uses.
///
/// * a unique index the Project keeps as a unique constraint (matched by
///   its db name) becomes `unique:<id>` without the `unique` flag; an index
///   keeps its Id in the Project, whatever its db name slugs to;
/// * enum values are keyed by the Project's value keys (the code spells
///   them in PascalCase), and carry no label: the db strings are not read.
fn normalise(
    lens: &mut Lens,
    real: Option<&Project>,
    base: Option<&BTreeMap<String, ObjectState>>,
) {
    for (id, o) in lens.objects.iter_mut() {
        let known = known_elements(real, base, id);
        let keys: Vec<String> = o.state.elements.keys().cloned().collect();
        let mut renames: Vec<(String, String)> = Vec::new();
        for k in &keys {
            let Some(a) = o.state.elements.get(k) else {
                continue;
            };
            if !(k.starts_with("index:") || k.starts_with("unique:")) {
                continue;
            }
            let own = k.split_once(':').map(|x| x.1).unwrap_or("");
            let name = match a.get("db_name") {
                Some(Val::Str(n)) => n.as_str(),
                _ => own,
            };
            // a plain index never becomes a unique constraint
            let is_unique = a.get("unique") == Some(&Val::Bool(true));
            if let Some((target, _)) = known
                .iter()
                .find(|(t, n)| n == name && (is_unique || t.starts_with("index:")))
            {
                if target != k {
                    renames.push((k.clone(), target.clone()));
                }
            }
        }
        for (from, to) in renames {
            if o.state.elements.contains_key(&to) {
                continue;
            }
            if let Some(a) = o.state.elements.remove(&from) {
                o.state.elements.insert(to, a);
            }
        }
        for (k, a) in o.state.elements.iter_mut() {
            if k.starts_with("unique:") {
                a.remove("unique");
            }
            if let Some((_, own)) = k.split_once(':') {
                if a.get("db_name") == Some(&Val::Str(own.to_string())) {
                    a.remove("db_name");
                }
            }
        }
        // enum values
        let known_values: BTreeSet<String> = real
            .and_then(|p| p.manifest.enums.get(id))
            .map(|e| e.values.keys().cloned().collect::<Vec<_>>())
            .into_iter()
            .flatten()
            .chain(
                base.and_then(|b| b.get(id))
                    .into_iter()
                    .flat_map(|s| s.elements.keys())
                    .filter_map(|k| k.strip_prefix("value:").map(String::from)),
            )
            .collect();
        let value_keys: Vec<String> = o
            .state
            .elements
            .keys()
            .filter(|k| k.starts_with("value:"))
            .cloned()
            .collect();
        for k in value_keys {
            let own = k.trim_start_matches("value:").to_string();
            let target = known_values
                .iter()
                .find(|v| **v == own || slugify(&pascal(v)) == own)
                .cloned()
                .unwrap_or(own);
            o.state.elements.remove(&k);
            o.state
                .elements
                .insert(format!("value:{target}"), Default::default());
        }
    }
}

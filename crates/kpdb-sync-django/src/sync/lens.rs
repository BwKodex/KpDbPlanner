//! Both sides of a sync as comparable states.
//!
//! The Project is seen *through the code*: it is exported to Django models
//! in memory and those are read back like any other code. So the Project's
//! side holds exactly what Django can express, and anything only the
//! Project keeps (display names, native types, ...) can never show up as a
//! difference. The code is read the same way; both sides name their Objects
//! and Fields by Id, found through `kpdb:` markers, the Baseline's db names,
//! or the Project's db names, in that order.

use std::collections::{BTreeMap, BTreeSet};

use kpdb_core::command::slugify;
use kpdb_core::export::django;
use kpdb_core::import::model::QualName;
use kpdb_core::import::ReadResult;
use kpdb_core::merge::{state_of, ObjectState, Val};
use kpdb_core::model::SourceConfig;
use kpdb_core::plan::{Change, Decisions, NewObject};
use kpdb_core::{Diagnostic, Project};

use crate::{read, ClassInfo, DjangoRead, PyFile};

/// The Dialect states are made under; Django models carry no native types,
/// so it never shows.
const DIALECT: &str = "postgresql";

#[derive(Debug, Clone)]
pub(crate) struct LensObject {
    pub state: ObjectState,
    /// The Object as an import would create it (to add it to the Project).
    pub new: NewObject,
    pub class: Option<ClassInfo>,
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

/// Import `read` into an empty Project to get its Objects with Ids.
fn lens_of(read: DjangoRead, ids: &BTreeMap<QualName, String>, fields: &Fields) -> Lens {
    let cfg = SourceConfig {
        kind: "django".into(),
        dialect: DIALECT.into(),
        ..Default::default()
    };
    let decisions = Decisions {
        id_hints: ids.clone(),
        field_id_hints: fields.clone(),
        ..Default::default()
    };
    let classes = read.classes;
    let plan = kpdb_core::plan::import::plan_with(
        &empty_project(),
        "django",
        &cfg,
        ReadResult {
            model: read.model,
            diagnostics: read.diagnostics,
        },
        None,
        &decisions,
    );
    let mut lens = Lens {
        diagnostics: plan.diagnostics,
        ..Default::default()
    };
    for c in plan.changes {
        if let Change::AddObject(mut o) = c {
            o.source = None;
            let class = ids
                .iter()
                .find(|(_, id)| **id == o.id)
                .and_then(|(t, _)| classes.iter().find(|c| &c.table == t))
                .cloned();
            lens.objects.insert(
                o.id.clone(),
                LensObject {
                    state: state_of(&o, DIALECT),
                    new: *o,
                    class,
                },
            );
        }
    }
    lens
}

type Fields = BTreeMap<QualName, BTreeMap<String, String>>;

/// The generated models of the Project and what they read as.
pub(crate) struct ProjectSide {
    pub lens: Lens,
    /// The generated files (path relative to the code folder, text).
    pub files: Vec<PyFile>,
    pub diagnostics: Vec<Diagnostic>,
}

pub(crate) fn project_side(project: &Project) -> ProjectSide {
    let export = django::generate(project);
    let files: Vec<PyFile> = export
        .files
        .iter()
        .map(|(path, text)| PyFile {
            path: path.clone(),
            text: text.clone(),
        })
        .collect();
    let read = read(&files);
    let ids = read.marker_ids.clone();
    let fields = read.field_markers.clone();
    let mut lens = lens_of(read, &ids, &fields);
    lens.diagnostics.clear();
    ProjectSide {
        lens,
        files,
        diagnostics: export.diagnostics,
    }
}

/// The Id an element of `base` or `project` gives to column `col`.
fn field_with_db_name(state: Option<&ObjectState>, col: &str) -> Option<String> {
    state?.elements.iter().find_map(|(k, a)| {
        let fid = k.strip_prefix("field:")?;
        (a.get("db_name") == Some(&Val::Str(col.to_string()))).then(|| fid.to_string())
    })
}

fn table_of(state: &ObjectState) -> Option<&str> {
    match state.elements.get("")?.get("db_name")? {
        Val::Str(s) => Some(s),
        _ => None,
    }
}

/// The code, read and given Ids.
pub(crate) fn code_side(
    files: &[PyFile],
    base: &BTreeMap<String, ObjectState>,
    project: &Lens,
) -> Lens {
    let mut read = read(files);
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
    let tables: Vec<QualName> = read.model.objects.iter().map(|o| o.name.clone()).collect();
    // Markers first, so a name match cannot take an Id a marker claims.
    for t in &tables {
        if let Some(m) = read.marker_ids.get(t) {
            if assigned.insert(m.clone()) {
                ids.insert(t.clone(), m.clone());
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
    for o in &read.model.objects {
        let kpdb_core::import::model::ObjectBody::Table(table) = &o.body else {
            continue;
        };
        let id = &ids[&o.name];
        let (b, p) = (base.get(id), project.objects.get(id).map(|o| &o.state));
        let marked = read.field_markers.get(&o.name);
        let mut known: BTreeSet<String> = [b, p]
            .into_iter()
            .flatten()
            .flat_map(|s| s.elements.keys())
            .filter_map(|k| k.strip_prefix("field:").map(String::from))
            .collect();
        let mut out: BTreeMap<String, String> = BTreeMap::new();
        let mut used: BTreeSet<String> = BTreeSet::new();
        for col in table.columns.keys() {
            if let Some(m) = marked.and_then(|m| m.get(col)) {
                if used.insert(m.clone()) {
                    out.insert(col.clone(), m.clone());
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
    let diagnostics = std::mem::take(&mut read.diagnostics);
    read.diagnostics = diagnostics;
    lens_of(read, &ids, &fields)
}

//! Helpers of re-import: what the Project holds for an Object, stable Field
//! Ids, and how alike two Source Objects are (for rename suggestions).

use std::collections::{BTreeMap, BTreeSet};

use indexmap::IndexMap;

use super::*;
use crate::command::slugify;
use crate::import::model::*;
use crate::model::{self, ObjectKind};
use crate::project::Project;

/// Objects of Source `source` already in the Project, by their db name.
pub(super) fn project_refs(
    project: &Project,
    source: &str,
) -> BTreeMap<QualName, (String, &'static str)> {
    let m = &project.manifest;
    let mut out = BTreeMap::new();
    let mut add = |id: &String, kind, s: &Option<model::ObjectSource>, db: &Option<String>| {
        if let Some(s) = s.as_ref().filter(|s| s.source.as_deref() == Some(source)) {
            if let Some(n) = s.db_name.clone().or_else(|| db.clone()) {
                out.insert(
                    QualName {
                        schema: s.schema.clone(),
                        name: n,
                    },
                    (id.clone(), kind),
                );
            }
        }
    };
    for (id, t) in &m.tables {
        add(id, "table", &t.source, &t.db_name);
    }
    for (id, v) in &m.views {
        add(id, "view", &v.source, &v.db_name);
    }
    for (id, e) in &m.enums {
        add(id, "enum", &e.source, &e.db_name);
    }
    for (id, q) in &m.sequences {
        add(id, "sequence", &q.source, &q.db_name);
    }
    out
}

/// The Group of an Object in the Project (`None`: root), if it exists.
pub(super) fn group_of_object(project: &Project, id: &str) -> Option<Option<String>> {
    let m = &project.manifest;
    match m.objects().into_iter().find(|(i, _)| *i == id)?.1 {
        ObjectKind::Table => Some(m.tables[id].group.clone()),
        ObjectKind::View => Some(m.views[id].group.clone()),
        ObjectKind::Enum => Some(m.enums[id].group.clone()),
        ObjectKind::Sequence => Some(m.sequences[id].group.clone()),
        ObjectKind::Procedure => Some(m.procedures[id].group.clone()),
        ObjectKind::Trigger => Some(m.triggers[id].group.clone()),
    }
}

fn new_default(d: &model::Default) -> Option<NewDefault> {
    if let Some(v) = &d.value {
        Some(NewDefault::Value { value: v.clone() })
    } else if let Some(e) = &d.expression {
        Some(NewDefault::Expression {
            expression: e.clone(),
        })
    } else {
        d.sequence.as_ref().map(|s| NewDefault::Sequence {
            sequence: s.clone(),
        })
    }
}

/// What the Project holds for Object `id`, in the form an import would have
/// created it, so the two compare attribute by attribute. Only the kinds an
/// import creates are covered.
pub(super) fn project_object(project: &Project, id: &str, dialect: &str) -> Option<NewObject> {
    let m = &project.manifest;
    let kind = m.objects().into_iter().find(|(i, _)| *i == id)?.1;
    let obj = |kind: &str, db: &Option<String>, comment: &Option<String>, body| NewObject {
        id: id.to_string(),
        kind: kind.to_string(),
        group: None,
        db_name: db.clone().unwrap_or_default(),
        comment: comment.clone(),
        source: None,
        body,
    };
    Some(match kind {
        ObjectKind::Table => {
            let t = &m.tables[id];
            let fields = t
                .fields
                .iter()
                .map(|(fid, f)| NewField {
                    id: fid.clone(),
                    db_name: f.db_name.clone().unwrap_or_default(),
                    ty: f.ty.clone(),
                    bits: f.bits,
                    length: f.length,
                    precision: f.precision,
                    scale: f.scale,
                    timezone: f.timezone,
                    native: f.native.get(dialect).cloned(),
                    enum_ref: f.enum_ref.clone(),
                    nullable: f.nullable,
                    identity: f.identity,
                    default: f.default.as_ref().and_then(new_default),
                    comment: f.comment.clone(),
                })
                .collect();
            let body = NewBody::Table(NewTable {
                fields,
                primary_key: t.primary_key.clone(),
                unique: t
                    .unique
                    .iter()
                    .map(|(k, u)| NewKey {
                        id: k.clone(),
                        db_name: u.db_name.clone(),
                        fields: u.fields.clone(),
                    })
                    .collect(),
                indexes: t
                    .indexes
                    .iter()
                    .map(|(k, i)| NewIndex {
                        id: k.clone(),
                        db_name: i.db_name.clone(),
                        fields: i.fields.clone(),
                        unique: i.unique,
                    })
                    .collect(),
                checks: t
                    .checks
                    .iter()
                    .map(|(k, c)| NewCheck {
                        id: k.clone(),
                        db_name: c.db_name.clone(),
                        expression: c.expression.clone(),
                    })
                    .collect(),
                foreign_keys: t
                    .foreign_keys
                    .iter()
                    .map(|(k, f)| NewForeignKey {
                        id: k.clone(),
                        db_name: f.db_name.clone(),
                        fields: f.fields.clone(),
                        references: f.references.clone(),
                        references_fields: f.references_fields.clone(),
                        on_delete: f.on_delete.clone(),
                        on_update: f.on_update.clone(),
                    })
                    .collect(),
            });
            obj("table", &t.db_name, &t.comment, body)
        }
        ObjectKind::View => {
            let v = &m.views[id];
            obj(
                "view",
                &v.db_name,
                &v.comment,
                NewBody::View {
                    definition: v.definition.clone(),
                    depends_on: v.depends_on.clone(),
                },
            )
        }
        ObjectKind::Enum => {
            let e = &m.enums[id];
            let values = e
                .values
                .iter()
                .map(|(k, v)| v.value.clone().unwrap_or_else(|| k.clone()))
                .collect();
            obj("enum", &e.db_name, &e.comment, NewBody::Enum { values })
        }
        ObjectKind::Sequence => {
            let q = &m.sequences[id];
            obj(
                "sequence",
                &q.db_name,
                &q.comment,
                NewBody::Sequence {
                    start: q.start,
                    increment: q.increment,
                    min_value: q.min_value,
                    max_value: q.max_value,
                    cycle: q.cycle,
                },
            )
        }
        ObjectKind::Procedure | ObjectKind::Trigger => return None,
    })
}

fn unique_id(taken: &BTreeSet<String>, base: &str) -> String {
    let mut id = base.to_string();
    let mut n = 2;
    while taken.contains(&id) {
        id = format!("{base}_{n}");
        n += 1;
    }
    id
}

/// The Field Id of every column of `t`: the Id of the Project's Field with
/// that db name, else the Id the column had in the Baseline's table, else a
/// new slug unused in the Table. Keeps Ids stable across re-imports.
pub(super) fn field_ids(
    t: &SourceTable,
    base: Option<&SourceTable>,
    proj: Option<&model::Table>,
    hints: Option<&BTreeMap<String, String>>,
) -> IndexMap<String, String> {
    let by_db: BTreeMap<&str, &String> = proj
        .into_iter()
        .flat_map(|p| p.fields.iter())
        .filter_map(|(id, f)| f.db_name.as_deref().map(|d| (d, id)))
        .collect();
    let mut used: BTreeSet<String> = proj
        .into_iter()
        .flat_map(|p| p.fields.keys().cloned())
        .collect();
    let base_ids: BTreeMap<&str, String> = match base {
        Some(b) => {
            let mut u = BTreeSet::new();
            b.columns
                .keys()
                .map(|c| {
                    let id = unique_id(&u, &slugify(c));
                    u.insert(id.clone());
                    (c.as_str(), id)
                })
                .collect()
        }
        None => BTreeMap::new(),
    };
    let mut out = IndexMap::new();
    for c in t.columns.keys() {
        let hint = hints
            .and_then(|h| h.get(c))
            .filter(|h| !out.values().any(|v| v == *h));
        let id = match hint.or_else(|| by_db.get(c.as_str()).copied()) {
            Some(id) => (*id).clone(),
            None => match base_ids.get(c.as_str()) {
                Some(id) => id.clone(),
                None => unique_id(&used, &slugify(c)),
            },
        };
        used.insert(id.clone());
        out.insert(c.clone(), id);
    }
    out
}

/// How alike two Objects of the same kind are, 0 to 100: for Tables the
/// share of columns (name and type) they have in common, so a renamed
/// table still matches after a few columns changed.
pub(super) fn similarity(a: &SourceObject, b: &SourceObject) -> u32 {
    let pct = |same: usize, all: usize| u32::try_from(same * 100 / all.max(1)).unwrap_or(0);
    match (&a.body, &b.body) {
        (ObjectBody::Table(x), ObjectBody::Table(y)) => {
            let ka: BTreeSet<(&String, &String)> =
                x.columns.iter().map(|(n, c)| (n, &c.ty)).collect();
            let kb: BTreeSet<(&String, &String)> =
                y.columns.iter().map(|(n, c)| (n, &c.ty)).collect();
            pct(ka.intersection(&kb).count(), ka.union(&kb).count())
        }
        (ObjectBody::Enum { values: x }, ObjectBody::Enum { values: y }) => {
            let (ka, kb): (BTreeSet<_>, BTreeSet<_>) = (x.iter().collect(), y.iter().collect());
            pct(ka.intersection(&kb).count(), ka.union(&kb).count())
        }
        (ObjectBody::View(x), ObjectBody::View(y)) => {
            if x.definition.is_some() && x.definition == y.definition {
                100
            } else {
                0
            }
        }
        (x @ ObjectBody::Sequence { .. }, y @ ObjectBody::Sequence { .. }) if x == y => 100,
        _ => 0,
    }
}

/// The least similarity at which a rename is suggested.
pub(super) const MIN_SIMILARITY: u32 = 60;

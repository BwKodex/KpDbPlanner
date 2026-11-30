//! Second pass: resolve relations between the collected models and build
//! the [`SourceModel`].

use kpdb_core::import::model::*;

use crate::models::{diag, Model};
use crate::{codes, DjangoRead};

/// The model a relation target names, as an index into `models`.
fn target_of(models: &[Model], from: usize, target: &str) -> Option<usize> {
    if target == "self" {
        return Some(from);
    }
    let (app, class) = match target.rsplit_once('.') {
        Some((a, c)) => (Some(a.rsplit('.').next().unwrap_or(a)), c),
        None => (None, target),
    };
    let hits: Vec<usize> = (0..models.len())
        .filter(|&i| models[i].class.eq_ignore_ascii_case(class))
        .filter(|&i| app.is_none_or(|a| models[i].app.eq_ignore_ascii_case(a)))
        .collect();
    match hits.as_slice() {
        [one] => Some(*one),
        [] => None,
        many => many
            .iter()
            .copied()
            .find(|&i| models[i].app == models[from].app),
    }
}

pub fn build(models: Vec<Model>, out: &mut DjangoRead) {
    // Relations first, while every model is still whole.
    let mut resolved: Vec<Vec<(usize, Option<usize>)>> = Vec::new();
    for (mi, m) in models.iter().enumerate() {
        resolved.push(
            m.cols
                .iter()
                .enumerate()
                .filter_map(|(ci, c)| {
                    c.fk.as_ref()
                        .map(|r| (ci, target_of(&models, mi, &r.target)))
                })
                .collect(),
        );
    }
    // Column types of the targets' primary keys.
    let key_col = |ti: usize| -> Option<SourceColumn> {
        let t = &models[ti];
        let [pk] = t.primary_key.as_slice() else {
            return None;
        };
        t.cols
            .iter()
            .find(|c| &c.name == pk)
            .map(|c| c.column.clone())
    };
    let mut tables: Vec<SourceTable> = Vec::new();
    for (mi, m) in models.iter().enumerate() {
        let mut t = SourceTable::default();
        for c in &m.cols {
            t.columns.insert(c.name.clone(), c.column.clone());
        }
        t.primary_key = m.primary_key.clone();
        for (ci, target) in &resolved[mi] {
            let c = &m.cols[*ci];
            let Some(rel) = c.fk.as_ref() else {
                continue;
            };
            let Some(ti) = target else {
                out.diagnostics.push(diag(
                    codes::UNRESOLVED_RELATION,
                    format!(
                        "`{}.{}` points at `{}`, which is not among the imported models; the column is kept, the foreign key is dropped",
                        m.class, c.attr, rel.target
                    ),
                    &m.file,
                    c.line,
                ));
                continue;
            };
            let to_col = rel.to_field.as_ref().and_then(|f| {
                models[*ti]
                    .cols
                    .iter()
                    .find(|tc| &tc.attr == f || &tc.name == f)
            });
            let key = match to_col {
                Some(tc) => Some(tc.column.clone()),
                None => key_col(*ti),
            };
            if let Some(k) = key {
                let Some(col) = t.columns.get_mut(&c.name) else {
                    continue;
                };
                let nullable = col.nullable;
                *col = SourceColumn {
                    identity: false,
                    default: None,
                    comment: None,
                    nullable,
                    ..k
                };
            }
            if rel.constraint {
                t.foreign_keys.push(SourceForeignKey {
                    name: None,
                    columns: vec![c.name.clone()],
                    references: QualName::new(None, &models[*ti].table),
                    references_columns: to_col.map(|tc| vec![tc.name.clone()]).unwrap_or_default(),
                    on_delete: rel.on_delete.clone(),
                    on_update: None,
                });
            }
        }
        for c in &m.cols {
            if c.unique {
                t.unique.push(SourceUnique {
                    name: None,
                    columns: vec![c.name.clone()],
                });
            }
            if c.index {
                t.indexes.push(SourceIndex {
                    name: None,
                    columns: vec![c.name.clone()],
                    unique: false,
                });
            }
        }
        t.unique.extend(m.unique.iter().cloned());
        t.indexes.extend(m.indexes.iter().cloned());
        t.checks.extend(m.checks.iter().cloned());
        tables.push(t);
    }
    for m in &models {
        out.classes.push(crate::ClassInfo {
            app: m.app.clone(),
            class: m.class.clone(),
            file: m.file.clone(),
            table: QualName::new(None, &m.table),
            columns: m
                .cols
                .iter()
                .map(|c| (c.attr.clone(), c.name.clone()))
                .collect(),
        });
    }
    for (m, t) in models.iter().zip(tables) {
        for c in &m.cols {
            if let Some(f) = &c.marker {
                out.field_markers
                    .entry(QualName::new(None, &m.table))
                    .or_default()
                    .insert(c.name.clone(), f.clone());
            }
        }
        if let Some(id) = &m.marker {
            out.marker_ids
                .insert(QualName::new(None, &m.table), id.clone());
        }
        out.model.objects.push(SourceObject {
            name: QualName::new(None, &m.table),
            comment: m.comment.clone(),
            body: ObjectBody::Table(t),
        });
    }
}

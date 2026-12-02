//! Canvas interaction (#30): commands and scene extras that sit beside the
//! base command layer in `core.rs`.

use std::collections::HashMap;

use kpdb_core::command::SetHidden;
use kpdb_core::layout::{NodeKind, Resolved};

use crate::canvas_dto::*;
use crate::dto::*;
use crate::AppCore;

/// The hidden nodes whose parent is drawn (so unhiding one shows it).
pub(crate) fn hidden_items(resolved: &Resolved, names: &HashMap<&str, &str>) -> Vec<HiddenItem> {
    resolved
        .nodes
        .values()
        .filter(|n| n.hidden)
        .filter(|n| {
            n.parent
                .as_deref()
                .is_none_or(|p| resolved.nodes.get(p).is_some_and(|p| p.visible))
        })
        .map(|n| HiddenItem {
            id: n.id.clone(),
            kind: match n.kind {
                NodeKind::Group => "group",
                NodeKind::Object(k) => k.as_str(),
            }
            .into(),
            label: names
                .get(n.id.as_str())
                .unwrap_or(&n.id.as_str())
                .to_string(),
        })
        .collect()
}

/// Names shown in a collapsed Group's tile preview.
const PREVIEW_LEN: usize = 4;

#[derive(Default)]
pub(crate) struct GroupStats {
    pub groups: u32,
    pub objects: u32,
    pub preview: Vec<String>,
}

/// Counts and tile previews for every Group, in one pass over the nodes.
pub(crate) fn group_stats<'a>(
    resolved: &'a Resolved,
    names: &HashMap<&str, &str>,
) -> HashMap<&'a str, GroupStats> {
    let mut out: HashMap<&str, GroupStats> = HashMap::new();
    for n in resolved.nodes.values() {
        let is_group = n.kind == NodeKind::Group;
        let mut up = n.parent.as_deref();
        let mut direct = true;
        while let Some(g) = up {
            let st = out.entry(g).or_default();
            if !is_group {
                st.objects += 1;
            }
            if direct {
                if is_group {
                    st.groups += 1;
                }
                if !n.hidden && st.preview.len() < PREVIEW_LEN {
                    st.preview.push(
                        names
                            .get(n.id.as_str())
                            .unwrap_or(&n.id.as_str())
                            .to_string(),
                    );
                }
                direct = false;
            }
            up = resolved.nodes.get(g).and_then(|p| p.parent.as_deref());
        }
    }
    out
}

/// Relationships between drawn Objects, from foreign keys, view
/// dependencies and triggers.
pub(crate) fn links(project: &kpdb_core::project::Project, resolved: &Resolved) -> Vec<SceneLink> {
    let m = &project.manifest;
    // The box an Object is drawn as: itself, or the collapsed Group hiding it
    // (so a line still points at the Group). None when it is hidden.
    let drawn_as = |id: &str| -> Option<String> {
        let mut cur = id;
        loop {
            let n = resolved.nodes.get(cur)?;
            if n.visible {
                return Some(cur.to_string());
            }
            if n.hidden {
                return None;
            }
            cur = n.parent.as_deref()?;
        }
    };
    let mut out = Vec::new();
    let mut push = |from: &str, to: &str, kind: &str, name: &str, cardinality: &str| {
        if from == to {
            return;
        }
        if let (Some(from_box), Some(to_box)) = (drawn_as(from), drawn_as(to)) {
            if from_box != to_box {
                out.push(SceneLink {
                    from: from.into(),
                    to: to.into(),
                    kind: kind.into(),
                    name: name.into(),
                    cardinality: cardinality.into(),
                    from_box: (from_box != from).then_some(from_box),
                    to_box: (to_box != to).then_some(to_box),
                });
            }
        }
    };
    for (id, t) in &m.tables {
        for (name, fk) in &t.foreign_keys {
            let card = if fk_shape(t, fk).one_to_one {
                "one"
            } else {
                "many"
            };
            push(id, &fk.references, "fk", name, card);
        }
    }
    for (id, v) in &m.views {
        for dep in &v.depends_on {
            push(id, dep, "view", "", "");
        }
    }
    for (id, t) in &m.triggers {
        push(id, &t.table, "trigger", "", "");
    }
    out
}

/// What a foreign key is, as seen from its child Table.
pub(crate) struct FkShape {
    /// The child columns are the primary key or unique, so a parent has at
    /// most one child.
    pub one_to_one: bool,
    /// Every child column is nullable: a child may have no parent.
    pub optional: bool,
}

pub(crate) fn fk_shape(
    child: &kpdb_core::model::Table,
    fk: &kpdb_core::model::ForeignKey,
) -> FkShape {
    let optional = !fk.fields.is_empty()
        && fk
            .fields
            .iter()
            .all(|f| child.fields.get(f).is_some_and(|f| f.nullable));
    let covers = |cols: &Vec<String>| {
        let mut a = cols.clone();
        let mut b = fk.fields.clone();
        a.sort();
        b.sort();
        a == b
    };
    let one_to_one = covers(&child.primary_key)
        || child.unique.values().any(|u| covers(&u.fields))
        || child
            .indexes
            .values()
            .any(|i| i.unique && covers(&i.fields));
    FkShape {
        one_to_one,
        optional,
    }
}

/// The display name of a Table, view or trigger (its Id when it has none).
fn display(m: &kpdb_core::model::Manifest, id: &str) -> Option<(String, &'static str)> {
    if let Some(t) = m.tables.get(id) {
        return Some((t.display_name.clone().unwrap_or_else(|| id.into()), "table"));
    }
    if let Some(v) = m.views.get(id) {
        return Some((v.display_name.clone().unwrap_or_else(|| id.into()), "view"));
    }
    if let Some(t) = m.triggers.get(id) {
        return Some((
            t.display_name.clone().unwrap_or_else(|| id.into()),
            "trigger",
        ));
    }
    None
}

impl AppCore {
    /// What the link `kind` from `from` to `to` (a foreign key is named by
    /// `name`) means, for the tooltip. Refused when the link no longer exists.
    pub fn link_details(
        &self,
        from: &str,
        to: &str,
        kind: &str,
        name: &str,
    ) -> Result<LinkDetails, CommandError> {
        self.with(|s| {
            let m = &s.project().manifest;
            let gone = || {
                crate::core::error(
                    crate::core::NOT_FOUND,
                    &format!("no {kind} link from `{from}` to `{to}`"),
                )
            };
            let (a, a_kind) = display(m, from).ok_or_else(gone)?;
            let (b, b_kind) = display(m, to).ok_or_else(gone)?;
            let end =
                |id: &str, label: String, k: &str, role: &str, columns: Vec<String>| LinkEnd {
                    id: id.into(),
                    label,
                    kind: k.into(),
                    role: role.into(),
                    columns,
                };
            match kind {
                "fk" => {
                    let child = m.tables.get(from).ok_or_else(gone)?;
                    let fk = child.foreign_keys.get(name).ok_or_else(gone)?;
                    if fk.references != to {
                        return Err(gone());
                    }
                    let parent = m.tables.get(to).ok_or_else(gone)?;
                    let parent_cols = if fk.references_fields.is_empty() {
                        parent.primary_key.clone()
                    } else {
                        fk.references_fields.clone()
                    };
                    let FkShape {
                        one_to_one,
                        optional,
                    } = fk_shape(child, fk);
                    Ok(LinkDetails {
                        kind: "fk".into(),
                        name: Some(name.into()),
                        from: end(from, a, a_kind, "child", fk.fields.clone()),
                        to: end(to, b, b_kind, "parent", parent_cols),
                        on_delete: fk.on_delete.clone(),
                        on_update: fk.on_update.clone(),
                        relationship: Some(
                            if one_to_one {
                                "one-to-one"
                            } else {
                                "one-to-many"
                            }
                            .into(),
                        ),
                        optional: Some(optional),
                    })
                }
                "view" => {
                    let v = m.views.get(from).ok_or_else(gone)?;
                    if !v.depends_on.iter().any(|d| d == to) {
                        return Err(gone());
                    }
                    Ok(LinkDetails {
                        kind: "view".into(),
                        name: None,
                        from: end(from, a, a_kind, "view", vec![]),
                        to: end(to, b, b_kind, "reads from", vec![]),
                        on_delete: None,
                        on_update: None,
                        relationship: None,
                        optional: None,
                    })
                }
                "trigger" => {
                    let t = m.triggers.get(from).ok_or_else(gone)?;
                    if t.table != to {
                        return Err(gone());
                    }
                    Ok(LinkDetails {
                        kind: "trigger".into(),
                        name: Some(from.into()),
                        from: end(from, a, a_kind, "trigger", vec![]),
                        to: end(to, b, b_kind, "fires on", vec![]),
                        on_delete: None,
                        on_update: None,
                        relationship: None,
                        optional: None,
                    })
                }
                _ => Err(gone()),
            }
        })?
    }

    /// Hide or unhide Groups and Objects in the active Layout. Hiding a
    /// Group hides what it contains.
    pub fn set_hidden(&self, ids: &[&str], hidden: bool) -> Result<ChangeEvent, CommandError> {
        self.with(|s| {
            let layout = Self::edit_layout(s);
            let applied = s
                .apply(&SetHidden::new(&layout, ids, hidden))
                .map_err(Self::rejected)?;
            Ok(self.event(s, applied.changed_ids, false))
        })?
    }

    /// The pointer was released: the next drag of the same node starts a
    /// new undo step instead of merging into this one.
    pub fn end_drag(&self) -> Result<(), CommandError> {
        self.with(|s| s.end_coalescing())
    }

    /// The Field rows of each Table in `ids` that exists (others are
    /// skipped). The canvas asks for the Tables in view once it is zoomed in
    /// far enough to draw Fields; it is a cache to drop on every change.
    pub fn table_fields(&self, ids: &[String]) -> Result<Vec<TableFields>, CommandError> {
        self.with(|s| {
            let m = &s.project().manifest;
            ids.iter()
                .filter_map(|id| {
                    let t = m.tables.get(id)?;
                    Some(TableFields {
                        id: id.clone(),
                        fields: t
                            .fields
                            .iter()
                            .map(|(fid, f)| FieldRow {
                                id: fid.clone(),
                                type_label: kpdb_core::view::FieldView::new(fid, f).type_label(),
                                nullable: f.nullable,
                                identity: f.identity,
                                primary_key: t.primary_key.contains(fid),
                            })
                            .collect(),
                    })
                })
                .collect()
        })
    }
}

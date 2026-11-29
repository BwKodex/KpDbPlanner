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
    let drawn = |id: &str| resolved.nodes.get(id).is_some_and(|n| n.visible);
    let mut out = Vec::new();
    let mut push = |from: &str, to: &str, kind: &str| {
        if from != to && drawn(from) && drawn(to) {
            out.push(SceneLink {
                from: from.into(),
                to: to.into(),
                kind: kind.into(),
            });
        }
    };
    for (id, t) in &m.tables {
        for fk in t.foreign_keys.values() {
            push(id, &fk.references, "fk");
        }
    }
    for (id, v) in &m.views {
        for dep in &v.depends_on {
            push(id, dep, "view");
        }
    }
    for (id, t) in &m.triggers {
        push(id, &t.table, "trigger");
    }
    out
}

impl AppCore {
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
            ids.iter()
                .filter_map(|id| {
                    let kpdb_core::view::Shown::Table(t) = s.project().show(id)? else {
                        return None;
                    };
                    Some(TableFields {
                        id: id.clone(),
                        fields: t
                            .fields
                            .iter()
                            .map(|f| FieldRow {
                                id: f.id.clone(),
                                type_label: f.type_label(),
                                nullable: f.nullable,
                                identity: f.identity,
                                primary_key: t.primary_key.contains(&f.id),
                            })
                            .collect(),
                    })
                })
                .collect()
        })
    }
}

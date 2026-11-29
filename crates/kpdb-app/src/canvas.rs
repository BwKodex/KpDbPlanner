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
            label: names.get(n.id.as_str()).unwrap_or(&n.id.as_str()).to_string(),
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
                    st.preview
                        .push(names.get(n.id.as_str()).unwrap_or(&n.id.as_str()).to_string());
                }
                direct = false;
            }
            up = resolved.nodes.get(g).and_then(|p| p.parent.as_deref());
        }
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
}

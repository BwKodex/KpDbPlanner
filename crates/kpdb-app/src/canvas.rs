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

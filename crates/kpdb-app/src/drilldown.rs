//! The drill-down view (#34): one Group at a time, with breadcrumbs. It has
//! no positions of its own; children come in the canvas's reading order
//! (top to bottom, then left to right, by the active Layout's drawn boxes).
//! Which view a Project uses is an app setting keyed by the Project folder,
//! never a Project file and not an undoable edit.
//!
//! Codes (KP1650-KP1669): `KP1650` unknown Group, `KP1652` the view setting
//! could not be saved. (An unknown view mode name is refused by IPC
//! deserialisation before it reaches the core.)

use kpdb_core::layout::NodeKind;

use crate::core::error;
use crate::drilldown_dto::*;
use crate::{AppCore, CommandError};

pub const UNKNOWN_GROUP: &str = "KP1650";
pub const SETTINGS_WRITE: &str = "KP1652";

/// The settings key for a Project's view: one key per Project folder.
fn view_key(project_dir: &std::path::Path) -> String {
    let dir = project_dir
        .canonicalize()
        .unwrap_or_else(|_| project_dir.to_path_buf());
    format!("view.mode.{}", dir.to_string_lossy())
}

impl AppCore {
    /// How the open Project is shown (`canvas` until the user chooses).
    pub fn view_mode(&self) -> Result<ViewMode, CommandError> {
        let key = self.with(|s| view_key(s.dir()))?;
        Ok(self.settings().get(&key).unwrap_or(ViewMode::Canvas))
    }

    /// Remember how the open Project is shown, in app settings only: not an
    /// edit, so no change event, no undo and no Project file is touched.
    pub fn set_view_mode(&self, mode: ViewMode) -> Result<(), CommandError> {
        let key = self.with(|s| view_key(s.dir()))?;
        self.settings().set(&key, &mode).map_err(|e| {
            error(
                SETTINGS_WRITE,
                &format!("cannot save the view setting: {e}"),
            )
        })
    }

    /// The children of `group` (`None`: the Project root) and the path of
    /// Groups leading to it. Hidden nodes are left out, as on the canvas.
    pub fn drill_down(&self, group: Option<&str>) -> Result<DrillDown, CommandError> {
        self.with(|s| {
            let resolved = s.layout();
            let listing = s.project().list(None);
            let label = |id: &str| {
                listing
                    .groups
                    .iter()
                    .map(|g| (&g.id, &g.display_name))
                    .chain(listing.objects.iter().map(|o| (&o.id, &o.display_name)))
                    .find(|(i, _)| i.as_str() == id)
                    .map_or_else(|| id.to_string(), |(_, n)| n.clone())
            };
            let mut crumbs = Vec::new();
            if let Some(g) = group {
                let mut up = match resolved.nodes.get(g) {
                    Some(n) if n.kind == NodeKind::Group => Some(g),
                    _ => return Err(error(UNKNOWN_GROUP, &format!("no Group `{g}`"))),
                };
                while let Some(id) = up {
                    crumbs.push(Crumb {
                        id: id.to_string(),
                        label: label(id),
                    });
                    up = resolved.nodes.get(id).and_then(|n| n.parent.as_deref());
                }
                crumbs.reverse();
            }
            let mut kids: Vec<_> = resolved
                .children(group)
                .into_iter()
                .filter(|n| !n.hidden)
                .collect();
            kids.sort_by(|a, b| (a.rect.y, a.rect.x, &a.id).cmp(&(b.rect.y, b.rect.x, &b.id)));
            let items = kids
                .into_iter()
                .map(|n| DrillItem {
                    id: n.id.clone(),
                    kind: match n.kind {
                        NodeKind::Group => "group",
                        NodeKind::Object(k) => k.as_str(),
                    }
                    .into(),
                    label: label(&n.id),
                    count: (n.kind == NodeKind::Group).then(|| {
                        resolved
                            .nodes
                            .values()
                            .filter(|c| c.kind != NodeKind::Group)
                            .filter(|c| {
                                let mut up = c.parent.as_deref();
                                while let Some(p) = up {
                                    if p == n.id {
                                        return true;
                                    }
                                    up = resolved.nodes.get(p).and_then(|x| x.parent.as_deref());
                                }
                                false
                            })
                            .count() as u32
                    }),
                })
                .collect();
            Ok(DrillDown {
                group: group.map(String::from),
                crumbs,
                items,
            })
        })?
    }
}

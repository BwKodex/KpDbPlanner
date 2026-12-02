//! Payload types added for the canvas interaction ticket (#30): kept in
//! their own file so the canvas can grow without reshaping `dto.rs`.

use serde::Serialize;
use ts_rs::TS;

/// A Group or Object the Layout hides: listed so the user can unhide it
/// (hidden nodes are not in the scene's drawn nodes).
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
pub struct HiddenItem {
    pub id: String,
    /// `group` or an Object kind.
    pub kind: String,
    pub label: String,
}

/// A relationship the canvas can draw between two drawn Objects.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
pub struct SceneLink {
    /// The referencing Object: the Table holding the foreign key, the view,
    /// the trigger.
    pub from: String,
    /// The Object it points at.
    pub to: String,
    /// `fk`, `view` (a view's dependency) or `trigger` (a trigger's Table).
    pub kind: String,
    /// The foreign key's constraint Id (empty for the other kinds). With
    /// `from`, `to` and `kind` it identifies the link for `link_details`.
    pub name: String,
    /// What the child end of a foreign key looks like on the canvas: `many`
    /// (one parent, many children) or `one` (the child columns are unique, so
    /// at most one child). Empty for views and triggers.
    pub cardinality: String,
    /// The collapsed Group the line starts at, when `from` is hidden inside
    /// one; absent when the line starts at `from` itself.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub from_box: Option<String>,
    /// The collapsed Group the line ends at, when `to` is hidden inside one;
    /// absent when the line ends at `to` itself.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub to_box: Option<String>,
}

/// One end of a link, for the tooltip.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
pub struct LinkEnd {
    pub id: String,
    /// The display name.
    pub label: String,
    /// `table`, `view` or `trigger`.
    pub kind: String,
    /// What this end is in the relationship: `child` / `parent` for a
    /// foreign key, `view` / `reads from`, `trigger` / `fires on`.
    pub role: String,
    /// The columns involved (a foreign key's; empty otherwise).
    pub columns: Vec<String>,
}

/// What a link means, loaded when the pointer rests on it.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
pub struct LinkDetails {
    /// `fk`, `view` or `trigger`.
    pub kind: String,
    /// The foreign key's constraint Id (or the trigger's own Id).
    pub name: Option<String>,
    /// The referencing end: the child, the view, the trigger.
    pub from: LinkEnd,
    /// The referenced end: the parent, what the view reads, the Table.
    pub to: LinkEnd,
    pub on_delete: Option<String>,
    pub on_update: Option<String>,
    /// Foreign keys: `one-to-many`, or `one-to-one` when the child columns
    /// are unique.
    pub relationship: Option<String>,
    /// Foreign keys: the child may have no parent (every child column is
    /// nullable).
    pub optional: Option<bool>,
}

/// The Field rows of one Table, for drawing a Table at the Fields zoom level.
#[derive(Debug, Clone, Serialize, TS)]
pub struct TableFields {
    pub id: String,
    pub fields: Vec<crate::dto::FieldRow>,
}

/// The reply to `scene_update` (ADR 0010): the whole scene, or only the nodes
/// that changed since the scene the frontend already holds. The frontend
/// applies it to a cache the controller owns; it is never a second model, and
/// a full scene replaces the cache outright.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SceneUpdate {
    /// The whole scene. `serial` names it for the next request.
    Full {
        serial: u32,
        scene: crate::dto::Scene,
    },
    /// The scene `base` with `nodes` replaced by these versions (by Id);
    /// everything else, including the order of the nodes, the hidden list,
    /// the links, the label colour and the Layout name, is unchanged. Sent
    /// only when the set of drawn nodes is the same as in `base`.
    Delta {
        base: u32,
        serial: u32,
        nodes: Vec<crate::dto::SceneNode>,
    },
}

impl SceneUpdate {
    /// Apply this update to the scene the frontend holds (`current`, which
    /// came with serial `held`) and return the new scene and its serial.
    /// Fails when a delta does not apply to what is held: the caller then
    /// asks again without a serial and gets a full scene. This is the
    /// reference for the TypeScript `applyUpdate`.
    pub fn apply_to(
        self,
        current: Option<crate::dto::Scene>,
        held: Option<u32>,
    ) -> Result<(crate::dto::Scene, u32), String> {
        match self {
            SceneUpdate::Full { serial, scene } => Ok((scene, serial)),
            SceneUpdate::Delta {
                base,
                serial,
                nodes,
            } => {
                let mut scene = current.ok_or("a delta needs a scene to apply to")?;
                if held != Some(base) {
                    return Err(format!("delta is for scene {base}, held {held:?}"));
                }
                for n in nodes {
                    match scene.nodes.iter_mut().find(|o| o.id == n.id) {
                        Some(slot) => *slot = n,
                        None => return Err(format!("delta names unknown node `{}`", n.id)),
                    }
                }
                Ok((scene, serial))
            }
        }
    }
}

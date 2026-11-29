//! Payload types added for the canvas interaction ticket (#30): kept in
//! their own file so the canvas can grow without reshaping `dto.rs`.

use serde::Serialize;
use ts_rs::TS;

/// A Group or Object the Layout hides: listed so the user can unhide it
/// (hidden nodes are not in the scene's drawn nodes).
#[derive(Debug, Clone, Serialize, TS)]
pub struct HiddenItem {
    pub id: String,
    /// `group` or an Object kind.
    pub kind: String,
    pub label: String,
}

/// A relationship the canvas can draw between two drawn Objects.
#[derive(Debug, Clone, Serialize, TS)]
pub struct SceneLink {
    /// The referencing Object: the Table holding the foreign key, the view,
    /// the trigger.
    pub from: String,
    /// The Object it points at.
    pub to: String,
    /// `fk`, `view` (a view's dependency) or `trigger` (a trigger's Table).
    pub kind: String,
}

/// The Field rows of one Table, for drawing a Table at the Fields zoom level.
#[derive(Debug, Clone, Serialize, TS)]
pub struct TableFields {
    pub id: String,
    pub fields: Vec<crate::dto::FieldRow>,
}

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

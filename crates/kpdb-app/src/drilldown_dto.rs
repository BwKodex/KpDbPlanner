//! Payload types for the drill-down view (#34), in their own file.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// One step of the path from the Project root to the shown Group.
#[derive(Debug, Clone, Serialize, TS)]
pub struct Crumb {
    pub id: String,
    pub label: String,
}

/// A child of the shown Group. Groups can be entered.
#[derive(Debug, Clone, Serialize, TS)]
pub struct DrillItem {
    pub id: String,
    /// `group` or an Object kind.
    pub kind: String,
    pub label: String,
    /// Groups: how many Objects sit anywhere inside.
    pub count: Option<u32>,
}

/// One Group's contents. A cache to drop on every change event.
#[derive(Debug, Clone, Serialize, TS)]
pub struct DrillDown {
    /// The shown Group (`None`: the Project root).
    pub group: Option<String>,
    /// Groups from the top down to `group`; empty at the root.
    pub crumbs: Vec<Crumb>,
    /// Children in canvas reading order.
    pub items: Vec<DrillItem>,
}

/// How the Project is shown. Remembered per Project in app settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "lowercase")]
pub enum ViewMode {
    Canvas,
    Drilldown,
}

//! The bulk Layout command behind auto-arrange: writes many positions in one
//! step, so a single undo restores the Layout.

use toml_edit::{Item, Table, Value};

use super::edit::{diag, set_value, table_at_mut, unsupported};
use super::{Command, Tx};
use crate::diagnostic::Diagnostic;
use crate::layout::{self, codes};
use crate::project::CURRENT_FORMAT_VERSION;

/// One position to write: `x` and `y` relative to `parent` (`None`: root).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArrangedEntry {
    pub id: String,
    pub parent: Option<String>,
    pub x: i64,
    pub y: i64,
}

/// Write the positions of many Groups and Objects into one Layout (created
/// when missing). Other keys of an existing entry (hidden, collapsed, colour,
/// hand-written comments) are kept. Coordinates are snapped to the grid.
#[derive(Debug, Clone)]
pub struct ArrangeLayout {
    pub layout: String,
    pub entries: Vec<ArrangedEntry>,
}

fn write_position(t: &mut Table, e: &ArrangedEntry) {
    set_value(t, "parent", Value::from(e.parent.as_deref().unwrap_or("")));
    set_value(t, "x", Value::from(layout::snap(e.x)));
    set_value(t, "y", Value::from(layout::snap(e.y)));
}

impl Command for ArrangeLayout {
    fn apply(&self, tx: &mut Tx<'_>) -> Result<Vec<String>, Diagnostic> {
        if !layout::valid_name(&self.layout) {
            return Err(diag(
                codes::INVALID_NAME,
                format!(
                    "`{}` is not a valid Layout name (lowercase letters, digits, `_` and `-`)",
                    self.layout
                ),
                None,
            ));
        }
        let initial = format!("format_version = {CURRENT_FORMAT_VERSION}\n");
        let doc = tx.doc_mut_or_new(&layout::path_of(&self.layout), &initial)?;
        if !doc.contains_key("entries") {
            let mut t = Table::new();
            t.set_implicit(true);
            doc.insert("entries", Item::Table(t));
        }
        let entries = table_at_mut(doc, &["entries"])
            .ok_or_else(|| unsupported(&format!("the entries of Layout `{}`", self.layout)))?;
        // New entries go after every table already in the file, in order.
        let mut next = entries
            .iter()
            .filter_map(|(_, v)| v.as_table().and_then(Table::position))
            .max()
            .map_or(1, |p| p + 1);
        for e in &self.entries {
            let exists = entries.contains_key(&e.id);
            match entries.get_mut(&e.id).and_then(Item::as_table_mut) {
                Some(t) => write_position(t, e),
                None if exists => {
                    return Err(unsupported(&format!("the Layout entry for `{}`", e.id)))
                }
                None => {
                    let mut t = Table::new();
                    t.set_position(next);
                    next += 1;
                    t.decor_mut().set_prefix("\n");
                    write_position(&mut t, e);
                    entries.insert(&e.id, Item::Table(t));
                }
            }
        }
        Ok(self.entries.iter().map(|e| e.id.clone()).collect())
    }
}

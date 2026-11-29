//! Commands that combine other commands, so a gesture is one undo step.

use super::layout::{entry_mut, layout_doc, write_position};
use super::{Command, Tx};
use crate::diagnostic::Diagnostic;

/// Several commands applied in order as one command (one undo step, all or
/// nothing). Each one sees the Project as it was before the batch, so a
/// later command cannot name something an earlier one created; use
/// [`AddPlaced`] to create and position.
pub struct Batch {
    pub commands: Vec<Box<dyn Command>>,
}

impl Command for Batch {
    fn apply(&self, tx: &mut Tx<'_>) -> Result<Vec<String>, Diagnostic> {
        let mut changed: Vec<String> = Vec::new();
        for c in &self.commands {
            for id in c.apply(tx)? {
                if !changed.contains(&id) {
                    changed.push(id);
                }
            }
        }
        Ok(changed)
    }
}

/// Run `add` (an Add command that creates one Object or Group), then give
/// what it created a position in `layout`: `x`, `y` are relative to `parent`
/// (the Group the new node sits in; `None`: the root), snapped to the grid.
pub struct AddPlaced {
    add: Box<dyn Command>,
    layout: String,
    parent: Option<String>,
    x: i64,
    y: i64,
}

impl AddPlaced {
    pub fn new(
        add: Box<dyn Command>,
        layout: &str,
        parent: Option<&str>,
        x: i64,
        y: i64,
    ) -> Self {
        AddPlaced {
            add,
            layout: layout.into(),
            parent: parent.map(String::from),
            x,
            y,
        }
    }
}

impl Command for AddPlaced {
    fn apply(&self, tx: &mut Tx<'_>) -> Result<Vec<String>, Diagnostic> {
        let changed = self.add.apply(tx)?;
        if let Some(id) = changed.first() {
            let doc = layout_doc(tx, &self.layout)?;
            write_position(entry_mut(doc, id)?, self.parent.as_deref(), self.x, self.y);
        }
        Ok(changed)
    }
}

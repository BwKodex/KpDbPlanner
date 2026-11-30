//! Bulk edits: one command, one undo step, many targets. (Bulk move and
//! delete live next to their single forms: `BulkMoveObjects`,
//! `BulkDeleteObjects`.)

use super::edit::{table_at_mut, unsupported};
use super::field::{field_path, no_field, set_or_remove, FieldEdit};
use super::object::{edit_object, ObjectAttr};
use super::{Command, Tx};
use crate::diagnostic::Diagnostic;

/// Apply the same edits to many Fields, given as (table Id, Field Id).
/// All or nothing: one unknown target rejects the whole edit.
#[derive(Debug, Clone)]
pub struct BulkEditFields {
    pub targets: Vec<(String, String)>,
    pub edits: Vec<FieldEdit>,
}

impl Command for BulkEditFields {
    fn apply(&self, tx: &mut Tx<'_>) -> Result<Vec<String>, Diagnostic> {
        let mut changed = Vec::new();
        for (table, field) in &self.targets {
            let file = tx.table_file(table)?;
            if !tx.project().manifest.tables[table]
                .fields
                .contains_key(field)
            {
                return Err(no_field(table, field));
            }
            let t = table_at_mut(
                tx.doc_at(&file, &field_path(table, field))?,
                &field_path(table, field),
            )
            .ok_or_else(|| unsupported(&format!("Field `{table}.{field}`")))?;
            for e in &self.edits {
                let (k, v) = e.key_and_value();
                set_or_remove(t, k, v);
            }
            changed.push(format!("{table}.{field}"));
        }
        Ok(changed)
    }
}

/// Apply the same attribute edits to many Objects (a comment, say), given
/// by Id. All or nothing.
#[derive(Debug, Clone)]
pub struct BulkEditObjects {
    pub ids: Vec<String>,
    pub attrs: Vec<ObjectAttr>,
}

impl Command for BulkEditObjects {
    fn apply(&self, tx: &mut Tx<'_>) -> Result<Vec<String>, Diagnostic> {
        for id in &self.ids {
            edit_object(tx, id, &self.attrs)?;
        }
        Ok(self.ids.clone())
    }
}

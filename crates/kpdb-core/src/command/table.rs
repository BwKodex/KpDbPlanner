//! Table commands.

use toml_edit::{value, Table};

use super::edit::{diag, insert_table};
use super::{codes, Command, Tx};
use crate::diagnostic::Diagnostic;

/// Add a Table. Without an `id` it defaults from the db name (or display
/// name) as a slug, made unique. `group` is a Group Id; `None` is the root.
#[derive(Debug, Clone, Default)]
pub struct AddTable {
    pub id: Option<String>,
    pub group: Option<String>,
    pub db_name: Option<String>,
    pub display_name: Option<String>,
}

impl Command for AddTable {
    fn apply(&self, tx: &mut Tx<'_>) -> Result<Vec<String>, Diagnostic> {
        let id = match &self.id {
            Some(id) => id.clone(),
            None => tx.suggest_id(
                self.db_name
                    .as_deref()
                    .or(self.display_name.as_deref())
                    .unwrap_or("table"),
            ),
        };
        if tx.project().manifest.tables.contains_key(&id) {
            return Err(diag(
                codes::ALREADY_EXISTS,
                format!("a Table with Id `{id}` already exists"),
                Some(id),
            ));
        }
        let file = tx.group_file(self.group.as_deref())?;
        let mut t = Table::new();
        if !tx.is_split() {
            if let Some(g) = &self.group {
                t.insert("group", value(g.as_str()));
            }
        }
        if let Some(n) = &self.db_name {
            t.insert("db_name", value(n.as_str()));
        }
        if let Some(n) = &self.display_name {
            t.insert("display_name", value(n.as_str()));
        }
        insert_table(tx.doc_mut(&file)?, &["tables"], &id, t, &[&["tables"]])?;
        tx.order_add("tables", &id)?;
        tx.check_reserved(&id);
        Ok(vec![id])
    }
}

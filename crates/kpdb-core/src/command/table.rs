//! Table commands.

use toml_edit::{value, Table, Value};

use super::edit::{diag, table_at_mut, unsupported};
use super::field::set_or_remove;
use super::{codes, Command, Tx};
use crate::diagnostic::Diagnostic;

/// Delete a Table with its Fields and constraints. Rejected when anything
/// still refers to it (a foreign key, a trigger, a view dependency).
#[derive(Debug, Clone)]
pub struct DeleteTable {
    pub id: String,
}

impl Command for DeleteTable {
    fn apply(&self, tx: &mut Tx<'_>) -> Result<Vec<String>, Diagnostic> {
        let file = tx.table_file(&self.id)?;
        let tables = table_at_mut(tx.doc_at(&file, &["tables", &self.id])?, &["tables"])
            .ok_or_else(|| unsupported(&format!("Table `{}`", self.id)))?;
        tables.remove(&self.id);
        tx.order_remove("tables", &self.id)?;
        Ok(vec![self.id.clone()])
    }
}

/// One attribute change of a Table. `None` removes the attribute.
#[derive(Debug, Clone, PartialEq)]
pub enum TableEdit {
    DbName(Option<String>),
    DisplayName(Option<String>),
    Comment(Option<String>),
}

/// Change attributes of a Table. Its Id never changes.
#[derive(Debug, Clone)]
pub struct EditTable {
    pub id: String,
    pub edits: Vec<TableEdit>,
}

impl Command for EditTable {
    fn apply(&self, tx: &mut Tx<'_>) -> Result<Vec<String>, Diagnostic> {
        let file = tx.table_file(&self.id)?;
        let t = table_at_mut(
            tx.doc_at(&file, &["tables", &self.id])?,
            &["tables", &self.id],
        )
        .ok_or_else(|| unsupported(&format!("Table `{}`", self.id)))?;
        for e in &self.edits {
            let (key, v) = match e {
                TableEdit::DbName(v) => ("db_name", v),
                TableEdit::DisplayName(v) => ("display_name", v),
                TableEdit::Comment(v) => ("comment", v),
            };
            set_or_remove(t, key, v.as_deref().map(Value::from));
        }
        Ok(vec![self.id.clone()])
    }
}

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
        tx.insert_table(&file, &["tables"], &id, t, &[&["tables"]])?;
        tx.order_add("tables", &id)?;
        tx.check_reserved(&id);
        Ok(vec![id])
    }
}

//! Foreign-key commands.

use toml_edit::{value, Item, Table};

use super::constraint::{insert_constraint, str_array};
use super::edit::{diag, table_at_mut, unsupported};
use super::field::set_or_remove;
use super::{codes, Command, Tx};
use crate::diagnostic::Diagnostic;

/// Add a foreign key. With `create_missing`, a column named in `fields` that
/// the Table lacks is created first, copying the type (with its length,
/// precision and so on) and the nullability of the Field it will reference,
/// all in the same undoable step.
#[derive(Debug, Clone)]
pub struct AddForeignKey {
    pub table: String,
    pub id: String,
    pub fields: Vec<String>,
    /// The Id of the referenced Table.
    pub references: String,
    /// Empty: the referenced Table's primary key.
    pub references_fields: Vec<String>,
    pub on_delete: Option<String>,
    pub on_update: Option<String>,
    pub db_name: Option<String>,
    pub create_missing: bool,
}

impl Command for AddForeignKey {
    fn apply(&self, tx: &mut Tx<'_>) -> Result<Vec<String>, Diagnostic> {
        let file = tx.table_file(&self.table)?;
        let mut changed = Vec::new();
        if self.create_missing {
            changed.extend(self.create_missing_columns(tx, &file)?);
        }
        let mut t = Table::new();
        t.insert("fields", Item::Value(str_array(&self.fields)));
        t.insert("references", value(self.references.as_str()));
        if !self.references_fields.is_empty() {
            t.insert(
                "references_fields",
                Item::Value(str_array(&self.references_fields)),
            );
        }
        for (k, v) in [
            ("on_delete", &self.on_delete),
            ("on_update", &self.on_update),
            ("db_name", &self.db_name),
        ] {
            if let Some(v) = v {
                t.insert(k, value(v.as_str()));
            }
        }
        changed.extend(insert_constraint(
            tx,
            &self.table,
            "foreign_keys",
            &self.id,
            t,
        )?);
        Ok(changed)
    }
}

impl AddForeignKey {
    fn create_missing_columns(
        &self,
        tx: &mut Tx<'_>,
        file: &str,
    ) -> Result<Vec<String>, Diagnostic> {
        let manifest = &tx.project().manifest;
        let source = &manifest.tables[&self.table];
        let target = manifest.tables.get(&self.references).ok_or_else(|| {
            diag(
                codes::NOT_FOUND,
                format!("no Table with Id `{}`", self.references),
                Some(self.references.clone()),
            )
        })?;
        let target_fields = if self.references_fields.is_empty() {
            &target.primary_key
        } else {
            &self.references_fields
        };
        let mut new_columns = Vec::new();
        for (i, name) in self.fields.iter().enumerate() {
            if source.fields.contains_key(name) {
                continue;
            }
            let referenced = target_fields
                .get(i)
                .and_then(|f| target.fields.get(f))
                .ok_or_else(|| {
                    diag(
                        codes::FK_HELPER_NO_TARGET,
                        format!(
                            "cannot create column `{name}`: no referenced Field at position {} in `{}`",
                            i + 1,
                            self.references
                        ),
                        Some(format!("{}.{name}", self.table)),
                    )
                })?;
            let mut f = Table::new();
            f.insert("type", value(referenced.ty.as_str()));
            for (k, v) in [
                ("bits", referenced.bits),
                ("length", referenced.length),
                ("precision", referenced.precision),
                ("scale", referenced.scale),
            ] {
                if let Some(v) = v {
                    f.insert(k, value(i64::from(v)));
                }
            }
            for (k, v) in [
                ("unsigned", referenced.unsigned),
                ("timezone", referenced.timezone),
            ] {
                if let Some(v) = v {
                    f.insert(k, value(v));
                }
            }
            if let Some(e) = &referenced.enum_ref {
                f.insert("enum", value(e.as_str()));
            }
            if referenced.nullable {
                f.insert("nullable", value(true));
            }
            new_columns.push((name.clone(), f));
        }
        let table = self.table.as_str();
        let mut changed = Vec::new();
        for (name, f) in new_columns {
            tx.insert_table(
                file,
                &["tables", table, "fields"],
                &name,
                f,
                &[&["tables", table, "fields"], &["tables", table]],
            )?;
            changed.push(format!("{table}.{name}"));
        }
        Ok(changed)
    }
}

/// Change the referential actions of a foreign key. `None` leaves an action
/// alone; `Some(None)` removes it.
#[derive(Debug, Clone)]
pub struct EditForeignKey {
    pub table: String,
    pub id: String,
    pub on_delete: Option<Option<String>>,
    pub on_update: Option<Option<String>>,
}

impl Command for EditForeignKey {
    fn apply(&self, tx: &mut Tx<'_>) -> Result<Vec<String>, Diagnostic> {
        let file = tx.table_file(&self.table)?;
        let path = format!("{}.{}", self.table, self.id);
        if !tx.project().manifest.tables[&self.table]
            .foreign_keys
            .contains_key(&self.id)
        {
            return Err(diag(
                codes::NOT_FOUND,
                format!("Table `{}` has no foreign key `{}`", self.table, self.id),
                Some(path),
            ));
        }
        let t = table_at_mut(
            tx.doc_at(&file, &["tables", &self.table])?,
            &["tables", &self.table, "foreign_keys", &self.id],
        )
        .ok_or_else(|| unsupported(&format!("foreign key `{path}`")))?;
        for (k, v) in [
            ("on_delete", &self.on_delete),
            ("on_update", &self.on_update),
        ] {
            if let Some(v) = v {
                set_or_remove(t, k, v.as_deref().map(toml_edit::Value::from));
            }
        }
        Ok(vec![path])
    }
}

//! Constraint commands: primary key, unique constraints, indexes, checks.

use toml_edit::{value, Array, Item, Table, Value};

use super::edit::{diag, table_at_mut, unsupported};
use super::field::set_or_remove;
use super::{codes, Command, Tx};
use crate::diagnostic::Diagnostic;

pub(super) fn str_array(items: &[String]) -> Value {
    let mut a = Array::new();
    for i in items {
        a.push(i.as_str());
    }
    Value::Array(a)
}

/// Add a named section (`indexes`, `unique`, `checks`, `foreign_keys`) of a
/// Table, after its existing sections of that kind.
pub(super) fn insert_constraint(
    tx: &mut Tx<'_>,
    table: &str,
    section: &str,
    id: &str,
    body: Table,
) -> Result<Vec<String>, Diagnostic> {
    let file = tx.table_file(table)?;
    let exists = {
        let t = &tx.project().manifest.tables[table];
        match section {
            "indexes" => t.indexes.contains_key(id),
            "unique" => t.unique.contains_key(id),
            "checks" => t.checks.contains_key(id),
            _ => t.foreign_keys.contains_key(id),
        }
    };
    let path = format!("{table}.{id}");
    if exists {
        return Err(diag(
            codes::ALREADY_EXISTS,
            format!("Table `{table}` already has a constraint `{id}`"),
            Some(path),
        ));
    }
    tx.insert_table(
        &file,
        &["tables", table, section],
        id,
        body,
        &[&["tables", table, section], &["tables", table]],
    )?;
    Ok(vec![path])
}

fn with_db_name(t: &mut Table, db_name: &Option<String>) {
    if let Some(n) = db_name {
        t.insert("db_name", value(n.as_str()));
    }
}

/// Add an index on a Table.
#[derive(Debug, Clone)]
pub struct AddIndex {
    pub table: String,
    pub id: String,
    pub fields: Vec<String>,
    pub unique: bool,
    pub db_name: Option<String>,
}

impl Command for AddIndex {
    fn apply(&self, tx: &mut Tx<'_>) -> Result<Vec<String>, Diagnostic> {
        let mut t = Table::new();
        t.insert("fields", Item::Value(str_array(&self.fields)));
        if self.unique {
            t.insert("unique", value(true));
        }
        with_db_name(&mut t, &self.db_name);
        insert_constraint(tx, &self.table, "indexes", &self.id, t)
    }
}

/// Add a unique constraint on a Table.
#[derive(Debug, Clone)]
pub struct AddUnique {
    pub table: String,
    pub id: String,
    pub fields: Vec<String>,
    pub db_name: Option<String>,
}

impl Command for AddUnique {
    fn apply(&self, tx: &mut Tx<'_>) -> Result<Vec<String>, Diagnostic> {
        let mut t = Table::new();
        t.insert("fields", Item::Value(str_array(&self.fields)));
        with_db_name(&mut t, &self.db_name);
        insert_constraint(tx, &self.table, "unique", &self.id, t)
    }
}

/// Add a check constraint on a Table.
#[derive(Debug, Clone)]
pub struct AddCheck {
    pub table: String,
    pub id: String,
    pub expression: String,
    pub db_name: Option<String>,
}

impl Command for AddCheck {
    fn apply(&self, tx: &mut Tx<'_>) -> Result<Vec<String>, Diagnostic> {
        let mut t = Table::new();
        t.insert("expression", value(self.expression.as_str()));
        with_db_name(&mut t, &self.db_name);
        insert_constraint(tx, &self.table, "checks", &self.id, t)
    }
}

/// Replace a Table's primary key (an empty list removes it).
#[derive(Debug, Clone)]
pub struct SetPrimaryKey {
    pub table: String,
    pub fields: Vec<String>,
}

impl Command for SetPrimaryKey {
    fn apply(&self, tx: &mut Tx<'_>) -> Result<Vec<String>, Diagnostic> {
        let file = tx.table_file(&self.table)?;
        let t = table_at_mut(
            tx.doc_at(&file, &["tables", &self.table])?,
            &["tables", &self.table],
        )
        .ok_or_else(|| unsupported(&format!("Table `{}`", self.table)))?;
        let v = (!self.fields.is_empty()).then(|| str_array(&self.fields));
        set_or_remove(t, "primary_key", v);
        Ok(vec![self.table.clone()])
    }
}

/// The kinds of named constraint a Table holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConstraintKind {
    Unique,
    Index,
    Check,
    ForeignKey,
}

impl ConstraintKind {
    pub(super) fn section(self) -> &'static str {
        match self {
            ConstraintKind::Unique => "unique",
            ConstraintKind::Index => "indexes",
            ConstraintKind::Check => "checks",
            ConstraintKind::ForeignKey => "foreign_keys",
        }
    }
}

/// Delete a unique constraint, index, check or foreign key by Id.
#[derive(Debug, Clone)]
pub struct DeleteConstraint {
    pub table: String,
    pub kind: ConstraintKind,
    pub id: String,
}

impl Command for DeleteConstraint {
    fn apply(&self, tx: &mut Tx<'_>) -> Result<Vec<String>, Diagnostic> {
        let file = tx.table_file(&self.table)?;
        let path = format!("{}.{}", self.table, self.id);
        let section = self.kind.section();
        let sec = table_at_mut(
            tx.doc_at(&file, &["tables", &self.table])?,
            &["tables", &self.table, section],
        );
        match sec {
            Some(sec) if sec.contains_key(&self.id) => {
                sec.remove(&self.id);
                Ok(vec![path])
            }
            _ => Err(diag(
                codes::NOT_FOUND,
                format!(
                    "Table `{}` has no {section} entry `{}`",
                    self.table, self.id
                ),
                Some(path),
            )),
        }
    }
}

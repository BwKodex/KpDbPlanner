//! Field commands.

use toml_edit::{value, Table, Value};

use super::edit::{diag, set_value, table_at_mut, unsupported};
use super::{codes, Command, Tx};
use crate::diagnostic::Diagnostic;

/// One attribute change of a Field. `None` removes the attribute; the
/// booleans remove the key when set to their default (`false`), since an
/// omitted `nullable` or `identity` already means `false`.
#[derive(Debug, Clone, PartialEq)]
pub enum FieldEdit {
    Type(String),
    Nullable(bool),
    Identity(bool),
    Length(Option<u32>),
    Bits(Option<u32>),
    Precision(Option<u32>),
    Scale(Option<u32>),
    Unsigned(bool),
    Timezone(bool),
    /// The enum Object an `enum` Field uses (stored as `enum`).
    EnumRef(Option<String>),
    /// The three defaults each replace the whole `default` (a Field has
    /// exactly one kind of default); `None` removes it.
    DefaultValue(Option<crate::model::Literal>),
    DefaultExpression(Option<String>),
    DefaultSequence(Option<String>),
    DbName(Option<String>),
    DisplayName(Option<String>),
    Comment(Option<String>),
}

impl FieldEdit {
    pub(super) fn key_and_value(&self) -> (&'static str, Option<Value>) {
        let s = |v: &Option<String>| v.as_deref().map(Value::from);
        let n = |v: &Option<u32>| v.map(|n| Value::from(i64::from(n)));
        match self {
            FieldEdit::Type(t) => ("type", Some(Value::from(t.as_str()))),
            FieldEdit::Nullable(b) => ("nullable", b.then(|| Value::from(true))),
            FieldEdit::Identity(b) => ("identity", b.then(|| Value::from(true))),
            FieldEdit::Length(v) => ("length", n(v)),
            FieldEdit::Bits(v) => ("bits", n(v)),
            FieldEdit::Precision(v) => ("precision", n(v)),
            FieldEdit::Scale(v) => ("scale", n(v)),
            FieldEdit::Unsigned(b) => ("unsigned", b.then(|| Value::from(true))),
            FieldEdit::Timezone(b) => ("timezone", b.then(|| Value::from(true))),
            FieldEdit::DefaultValue(v) => {
                ("default", v.as_ref().map(|l| default_of("value", l.into())))
            }
            FieldEdit::DefaultExpression(v) => {
                ("default", s(v).map(|x| default_of("expression", x)))
            }
            FieldEdit::DefaultSequence(v) => ("default", s(v).map(|x| default_of("sequence", x))),
            FieldEdit::EnumRef(v) => ("enum", s(v)),
            FieldEdit::DbName(v) => ("db_name", s(v)),
            FieldEdit::DisplayName(v) => ("display_name", s(v)),
            FieldEdit::Comment(v) => ("comment", s(v)),
        }
    }
}

fn default_of(key: &str, v: Value) -> Value {
    let mut t = toml_edit::InlineTable::new();
    t.insert(key, v);
    Value::InlineTable(t)
}

impl From<&crate::model::Literal> for Value {
    fn from(l: &crate::model::Literal) -> Value {
        use crate::model::Literal::*;
        match l {
            Bool(b) => Value::from(*b),
            Int(i) => Value::from(*i),
            Float(f) => Value::from(*f),
            Str(s) => Value::from(s.as_str()),
        }
    }
}

pub(super) fn set_or_remove(t: &mut Table, key: &str, v: Option<Value>) {
    match v {
        Some(v) => set_value(t, key, v),
        None => {
            t.remove(key);
        }
    }
}

pub(super) fn field_path<'a>(table: &'a str, field: &'a str) -> [&'a str; 4] {
    ["tables", table, "fields", field]
}

pub(super) fn no_field(table: &str, field: &str) -> Diagnostic {
    diag(
        codes::NOT_FOUND,
        format!("Table `{table}` has no Field `{field}`"),
        Some(format!("{table}.{field}")),
    )
}

/// Add a Field to a Table, after its existing Fields.
#[derive(Debug, Clone)]
pub struct AddField {
    pub table: String,
    pub id: String,
    /// A Logical type name.
    pub ty: String,
    /// Further attributes (nullable, length, display name, ...).
    pub edits: Vec<FieldEdit>,
}

impl Command for AddField {
    fn apply(&self, tx: &mut Tx<'_>) -> Result<Vec<String>, Diagnostic> {
        let file = tx.table_file(&self.table)?;
        let exists = tx.project().manifest.tables[&self.table]
            .fields
            .contains_key(&self.id);
        let path = format!("{}.{}", self.table, self.id);
        if exists {
            return Err(diag(
                codes::ALREADY_EXISTS,
                format!("Table `{}` already has a Field `{}`", self.table, self.id),
                Some(path),
            ));
        }
        let mut t = Table::new();
        t.insert("type", value(self.ty.as_str()));
        for e in &self.edits {
            let (k, v) = e.key_and_value();
            set_or_remove(&mut t, k, v);
        }
        let table = self.table.as_str();
        tx.insert_table(
            &file,
            &["tables", table, "fields"],
            &self.id,
            t,
            &[&["tables", table, "fields"], &["tables", table]],
        )?;
        Ok(vec![path])
    }
}

/// Change attributes of a Field. Its Id never changes.
#[derive(Debug, Clone)]
pub struct EditField {
    pub table: String,
    pub id: String,
    pub edits: Vec<FieldEdit>,
}

impl Command for EditField {
    fn apply(&self, tx: &mut Tx<'_>) -> Result<Vec<String>, Diagnostic> {
        let file = tx.table_file(&self.table)?;
        if !tx.project().manifest.tables[&self.table]
            .fields
            .contains_key(&self.id)
        {
            return Err(no_field(&self.table, &self.id));
        }
        let t = table_at_mut(
            tx.doc_at(&file, &field_path(&self.table, &self.id))?,
            &field_path(&self.table, &self.id),
        )
        .ok_or_else(|| unsupported(&format!("Field `{}.{}`", self.table, self.id)))?;
        for e in &self.edits {
            let (k, v) = e.key_and_value();
            set_or_remove(t, k, v);
        }
        Ok(vec![format!("{}.{}", self.table, self.id)])
    }
}

/// Delete a Field. Rejected while a key, index, foreign key or check still
/// names it.
#[derive(Debug, Clone)]
pub struct DeleteField {
    pub table: String,
    pub id: String,
}

impl Command for DeleteField {
    fn apply(&self, tx: &mut Tx<'_>) -> Result<Vec<String>, Diagnostic> {
        let file = tx.table_file(&self.table)?;
        if !tx.project().manifest.tables[&self.table]
            .fields
            .contains_key(&self.id)
        {
            return Err(no_field(&self.table, &self.id));
        }
        let fields = table_at_mut(
            tx.doc_at(&file, &["tables", &self.table])?,
            &["tables", &self.table, "fields"],
        )
        .ok_or_else(|| unsupported(&format!("Fields of `{}`", self.table)))?;
        fields.remove(&self.id);
        Ok(vec![format!("{}.{}", self.table, self.id)])
    }
}

//! Applying a Plan: one [`Command`], so the whole Plan (Groups, Objects and
//! the Baseline file) is a single Patch and a single undo step.
//!
//! New Objects are written as text appended to the file that holds their
//! Group (one parse per file, not one per Object), so a Plan of thousands
//! of Tables stays linear.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use indexmap::IndexMap;
use toml_edit::{DocumentMut, Value};

use super::{Change, NewBody, NewDefault, NewField, NewObject, NewTable, Plan};
use crate::command::{slugify, AddGroup, Command, Tx};
use crate::diagnostic::Diagnostic;
use crate::import::codes;
use crate::model::{Group, Literal};
use crate::split::GROUP_FILE;

pub(super) struct ApplyPlan<'a>(pub &'a Plan);

fn rejected(message: String) -> Diagnostic {
    Diagnostic {
        severity: crate::diagnostic::Severity::Error,
        code: codes::PLAN_REJECTED,
        message,
        file: None,
        line: None,
        id_path: None,
    }
}

fn chain(groups: &IndexMap<String, Group>, id: &str) -> Option<Vec<String>> {
    for (gid, g) in groups {
        if gid == id {
            return Some(vec![gid.clone()]);
        }
        if let Some(mut rest) = chain(&g.groups, id) {
            rest.insert(0, gid.clone());
            return Some(rest);
        }
    }
    None
}

/// A TOML string literal.
fn s(text: &str) -> String {
    Value::from(text).to_string().trim().to_string()
}

fn list(items: &[String]) -> String {
    format!(
        "[{}]",
        items.iter().map(|i| s(i)).collect::<Vec<_>>().join(", ")
    )
}

impl Command for ApplyPlan<'_> {
    fn apply(&self, tx: &mut Tx<'_>) -> Result<Vec<String>, Diagnostic> {
        let plan = self.0;
        let mut changed = Vec::new();
        // Group Id to its directory chain (split storage).
        let mut new_groups: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for c in &plan.changes {
            if let Change::AddGroup {
                id,
                parent,
                display_name,
            } = c
            {
                let parent_chain = match parent {
                    Some(p) => new_groups
                        .get(p)
                        .cloned()
                        .or_else(|| chain(&tx.project().manifest.groups, p))
                        .ok_or_else(|| rejected(format!("no Group with Id `{p}`")))?,
                    None => Vec::new(),
                };
                if let Some(p) = parent {
                    if !tx.project().manifest.groups.contains_key(p)
                        && chain(&tx.project().manifest.groups, p).is_none()
                    {
                        return Err(rejected(format!(
                            "Group `{id}` needs its parent `{p}` to exist already"
                        )));
                    }
                }
                changed.extend(
                    AddGroup {
                        id: id.clone(),
                        parent: parent.clone(),
                        display_name: display_name.clone(),
                        comment: None,
                        color: None,
                    }
                    .apply(tx)?,
                );
                let mut full = parent_chain;
                full.push(id.clone());
                new_groups.insert(id.clone(), full);
            }
        }

        super::apply_merge::apply(tx, plan, &new_groups, &mut changed)?;

        // Objects: text per target file.
        let mut chunks: BTreeMap<String, String> = BTreeMap::new();
        for c in &plan.changes {
            let Change::AddObject(o) = c else { continue };
            let file = if !tx.is_split() {
                tx.manifest_file().to_string()
            } else {
                match &o.group {
                    None => tx.manifest_file().to_string(),
                    Some(g) => {
                        let ch = new_groups
                            .get(g)
                            .cloned()
                            .or_else(|| chain(&tx.project().manifest.groups, g))
                            .ok_or_else(|| rejected(format!("no Group with Id `{g}`")))?;
                        format!("{}/{GROUP_FILE}", ch.join("/"))
                    }
                }
            };
            let single = !tx.is_split();
            let section = match &o.body {
                NewBody::Table(_) => "tables",
                NewBody::View { .. } => "views",
                NewBody::Enum { .. } => "enums",
                NewBody::Sequence { .. } => "sequences",
            };
            if tx
                .project()
                .manifest
                .objects()
                .iter()
                .any(|(i, _)| *i == o.id)
            {
                return Err(rejected(format!(
                    "an Object with Id `{}` already exists",
                    o.id
                )));
            }
            let chunk = chunks.entry(file).or_default();
            render_object(chunk, section, o, single, &plan.dialect);
            tx.order_add(section, &o.id)?;
            tx.check_reserved(&o.id);
            changed.push(o.id.clone());
        }
        for (file, chunk) in chunks {
            let doc = tx.doc_at_end(&file)?;
            let mut text = doc.to_string();
            if !text.is_empty() && !text.ends_with('\n') {
                text.push('\n');
            }
            text.push_str(&chunk);
            *doc = text.parse::<DocumentMut>().map_err(|e| {
                rejected(format!(
                    "cannot add Objects to `{file}`: {e} (the file uses a form the editor does not handle)"
                ))
            })?;
        }

        // The Baseline, replacing any earlier one of this Source.
        if plan.write_baseline {
            let path = crate::baseline::path_for(&plan.source);
            let doc = tx.doc_mut_or_new(&path, "")?;
            *doc = plan
                .baseline
                .to_toml()
                .parse::<DocumentMut>()
                .map_err(|e| rejected(format!("cannot write Baseline: {e}")))?;
        }
        Ok(changed)
    }
}

/// Optional `key = value` line.
fn kv(out: &mut String, key: &str, value: Option<String>) {
    if let Some(v) = value {
        let _ = writeln!(out, "{key} = {v}");
    }
}

fn render_object(out: &mut String, section: &str, o: &NewObject, single: bool, dialect: &str) {
    let id = &o.id;
    let _ = writeln!(out, "\n[{section}.{id}]");
    if single {
        kv(out, "group", o.group.as_deref().map(s));
    }
    kv(out, "db_name", Some(s(&o.db_name)));
    kv(out, "comment", o.comment.as_deref().map(s));
    match &o.body {
        NewBody::Table(t) => {
            if !t.primary_key.is_empty() {
                kv(out, "primary_key", Some(list(&t.primary_key)));
            }
        }
        NewBody::View {
            definition,
            depends_on,
        } => {
            if !depends_on.is_empty() {
                kv(out, "depends_on", Some(list(depends_on)));
            }
            kv(out, "definition", definition.as_deref().map(s));
        }
        NewBody::Sequence {
            start,
            increment,
            min_value,
            max_value,
            cycle,
        } => {
            kv(out, "start", start.map(|v| v.to_string()));
            kv(out, "increment", increment.map(|v| v.to_string()));
            kv(out, "min_value", min_value.map(|v| v.to_string()));
            kv(out, "max_value", max_value.map(|v| v.to_string()));
            kv(out, "cycle", cycle.map(|v| v.to_string()));
        }
        NewBody::Enum { .. } => {}
    }
    if let Some(src) = &o.source {
        let _ = writeln!(out, "\n[{section}.{id}.source]");
        kv(out, "source", Some(s(&src.source)));
        kv(out, "dialect", Some(s(&src.dialect)));
        kv(out, "schema", src.schema.as_deref().map(s));
        kv(out, "db_name", Some(s(&src.db_name)));
    }
    match &o.body {
        NewBody::Table(t) => render_table(out, id, t, dialect),
        NewBody::Enum { values } => {
            let mut used: Vec<String> = Vec::new();
            for label in values {
                let base = slugify(label);
                let mut key = base.clone();
                let mut n = 2;
                while used.contains(&key) {
                    key = format!("{base}_{n}");
                    n += 1;
                }
                used.push(key.clone());
                let _ = writeln!(out, "\n[enums.{id}.values.{key}]");
                if &key != label {
                    kv(out, "value", Some(s(label)));
                }
            }
        }
        _ => {}
    }
}

fn render_table(out: &mut String, id: &str, t: &NewTable, dialect: &str) {
    for f in &t.fields {
        render_field(out, id, f, dialect);
    }
    for k in &t.unique {
        let _ = writeln!(out, "\n[tables.{id}.unique.{}]", k.id);
        kv(out, "fields", Some(list(&k.fields)));
        kv(out, "db_name", k.db_name.as_deref().map(s));
    }
    for k in &t.indexes {
        let _ = writeln!(out, "\n[tables.{id}.indexes.{}]", k.id);
        kv(out, "fields", Some(list(&k.fields)));
        if k.unique {
            kv(out, "unique", Some("true".into()));
        }
        kv(out, "db_name", k.db_name.as_deref().map(s));
    }
    for k in &t.checks {
        let _ = writeln!(out, "\n[tables.{id}.checks.{}]", k.id);
        kv(out, "expression", Some(s(&k.expression)));
        kv(out, "db_name", k.db_name.as_deref().map(s));
    }
    for k in &t.foreign_keys {
        let _ = writeln!(out, "\n[tables.{id}.foreign_keys.{}]", k.id);
        kv(out, "fields", Some(list(&k.fields)));
        kv(out, "references", Some(s(&k.references)));
        if !k.references_fields.is_empty() {
            kv(out, "references_fields", Some(list(&k.references_fields)));
        }
        kv(out, "on_delete", k.on_delete.as_deref().map(s));
        kv(out, "on_update", k.on_update.as_deref().map(s));
        kv(out, "db_name", k.db_name.as_deref().map(s));
    }
}

fn render_field(out: &mut String, table: &str, f: &NewField, dialect: &str) {
    let p = format!("tables.{table}.fields.{}", f.id);
    let _ = writeln!(out, "\n[{p}]");
    kv(out, "type", Some(s(&f.ty)));
    kv(out, "bits", f.bits.map(|v| v.to_string()));
    kv(out, "length", f.length.map(|v| v.to_string()));
    kv(out, "precision", f.precision.map(|v| v.to_string()));
    kv(out, "scale", f.scale.map(|v| v.to_string()));
    kv(out, "timezone", f.timezone.map(|v| v.to_string()));
    kv(out, "enum", f.enum_ref.as_deref().map(s));
    if f.nullable {
        kv(out, "nullable", Some("true".into()));
    }
    if f.identity {
        kv(out, "identity", Some("true".into()));
    }
    kv(out, "db_name", Some(s(&f.db_name)));
    kv(out, "comment", f.comment.as_deref().map(s));
    if let Some(n) = &f.native {
        let _ = writeln!(out, "\n[{p}.native]");
        kv(out, dialect, Some(s(n)));
    }
    if let Some(d) = &f.default {
        let _ = writeln!(out, "\n[{p}.default]");
        match d {
            NewDefault::Value { value } => kv(
                out,
                "value",
                Some(match value {
                    Literal::Bool(b) => b.to_string(),
                    Literal::Int(i) => i.to_string(),
                    Literal::Float(x) => Value::from(*x).to_string().trim().to_string(),
                    Literal::Str(t) => s(t),
                }),
            ),
            NewDefault::Expression { expression } => kv(out, "expression", Some(s(expression))),
            NewDefault::Sequence { sequence } => kv(out, "sequence", Some(s(sequence))),
        }
    }
}

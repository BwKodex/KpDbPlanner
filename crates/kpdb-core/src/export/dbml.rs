//! Export a Project as DBML (<https://dbml.dbdiagram.io>): `kpdb export dbml`.
//!
//! One document holds the whole Project: a `Project` block, an `Enum` per
//! enum Object, a `Table` per Table, a `Ref` per foreign key and a
//! `TableGroup` per Group that directly holds Tables (DBML groups cannot
//! nest, so nested Groups become separate flat groups). Names are the db
//! names, falling back to the Ids. Views, procedures, triggers and sequences
//! have no DBML form and are left out.

use indexmap::IndexMap;

use crate::model::{Enum, Field, Group, Literal, Manifest, Table};
use crate::Project;

/// Export `project` as one DBML document.
pub fn export(project: &Project) -> String {
    let m = &project.manifest;
    let mut out = String::new();

    out.push_str(&format!(
        "Project {} {{\n",
        name(m.name.as_deref().unwrap_or("project"))
    ));
    if let Some(d) = m.dialects.first() {
        out.push_str(&format!("  database_type: {}\n", quote(d)));
    }
    out.push_str("}\n");

    for (id, e) in &m.enums {
        out.push('\n');
        out.push_str(&enum_block(id, e));
    }
    for (id, t) in &m.tables {
        out.push('\n');
        out.push_str(&table_block(id, t, m));
    }
    let mut refs = String::new();
    for (id, t) in &m.tables {
        for (fk_id, fk) in &t.foreign_keys {
            if let Some(r) = ref_line(id, t, fk_id, fk, m) {
                refs.push_str(&r);
            }
        }
    }
    if !refs.is_empty() {
        out.push('\n');
        out.push_str(&refs);
    }
    let mut groups = String::new();
    collect_groups(&m.groups, m, &mut groups);
    if !groups.is_empty() {
        out.push('\n');
        out.push_str(&groups);
    }
    out
}

/// An identifier: bare when it is a plain word, else double-quoted.
fn name(s: &str) -> String {
    let plain = !s.is_empty()
        && !s.starts_with(|c: char| c.is_ascii_digit())
        && s.chars().all(|c| c.is_alphanumeric() || c == '_');
    if plain {
        s.to_string()
    } else {
        format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
    }
}

/// A string literal: single-quoted, or triple-quoted when it spans lines.
fn quote(s: &str) -> String {
    let s = s.replace("\r\n", "\n");
    if s.contains('\n') {
        format!("'''{}'''", s.replace('\\', "\\\\").replace("'''", "\\'''"))
    } else {
        format!("'{}'", s.replace('\\', "\\\\").replace('\'', "\\'"))
    }
}

fn table_name(m: &Manifest, id: &str) -> String {
    let physical = m
        .tables
        .get(id)
        .and_then(|t| t.db_name.as_deref())
        .unwrap_or(id);
    name(physical)
}

fn field_name(t: &Table, id: &str) -> String {
    name(
        t.fields
            .get(id)
            .and_then(|f| f.db_name.as_deref())
            .unwrap_or(id),
    )
}

fn columns(t: &Table, ids: &[String]) -> String {
    let names: Vec<String> = ids.iter().map(|f| field_name(t, f)).collect();
    if names.len() == 1 {
        names[0].clone()
    } else {
        format!("({})", names.join(", "))
    }
}

fn enum_block(id: &str, e: &Enum) -> String {
    let mut s = format!("Enum {} {{\n", name(e.db_name.as_deref().unwrap_or(id)));
    for (vid, v) in &e.values {
        s.push_str(&format!("  {}", name(v.value.as_deref().unwrap_or(vid))));
        if let Some(c) = &v.comment {
            s.push_str(&format!(" [note: {}]", quote(c)));
        }
        s.push('\n');
    }
    s.push_str("}\n");
    s
}

fn table_block(id: &str, t: &Table, m: &Manifest) -> String {
    let mut s = format!("Table {} {{\n", table_name(m, id));
    let single_pk = (t.primary_key.len() == 1).then(|| t.primary_key[0].as_str());
    for (fid, f) in &t.fields {
        let ty = field_type(f, m);
        let mut settings: Vec<String> = Vec::new();
        if single_pk == Some(fid.as_str()) {
            settings.push("pk".into());
        }
        if f.identity {
            settings.push("increment".into());
        }
        if !f.nullable && single_pk != Some(fid.as_str()) {
            settings.push("not null".into());
        }
        if let Some(d) = &f.default {
            if let Some(v) = &d.value {
                settings.push(format!("default: {}", literal(v)));
            } else if let Some(e) = &d.expression {
                settings.push(format!("default: `{}`", e.replace('`', "'")));
            } else if let Some(sq) = &d.sequence {
                settings.push(format!("default: `nextval('{}')`", sq.replace('\'', "")));
            }
        }
        if let Some(c) = &f.comment {
            settings.push(format!("note: {}", quote(c)));
        }
        s.push_str(&format!(
            "  {} {}",
            name(f.db_name.as_deref().unwrap_or(fid)),
            ty
        ));
        if !settings.is_empty() {
            s.push_str(&format!(" [{}]", settings.join(", ")));
        }
        s.push('\n');
    }

    let mut indexes: Vec<String> = Vec::new();
    if t.primary_key.len() > 1 {
        indexes.push(format!("{} [pk]", columns(t, &t.primary_key)));
    }
    for (uid, u) in &t.unique {
        if u.fields.is_empty() {
            continue;
        }
        let label = u.db_name.as_deref().unwrap_or(uid);
        indexes.push(format!(
            "{} [unique, name: {}]",
            columns(t, &u.fields),
            quote(label)
        ));
    }
    for (iid, ix) in &t.indexes {
        if ix.fields.is_empty() {
            continue;
        }
        let label = ix.db_name.as_deref().unwrap_or(iid);
        let kind = if ix.unique { "unique, " } else { "" };
        indexes.push(format!(
            "{} [{kind}name: {}]",
            columns(t, &ix.fields),
            quote(label)
        ));
    }
    if !indexes.is_empty() {
        s.push_str("\n  indexes {\n");
        for i in indexes {
            s.push_str(&format!("    {i}\n"));
        }
        s.push_str("  }\n");
    }
    if let Some(c) = &t.comment {
        s.push_str(&format!("\n  Note: {}\n", quote(c)));
    }
    s.push_str("}\n");
    s
}

fn field_type(f: &Field, m: &Manifest) -> String {
    let ty = match f.ty.as_str() {
        "boolean" => "boolean".to_string(),
        "integer" => match (f.bits, f.unsigned == Some(true)) {
            (Some(b), false) if b <= 16 => "smallint",
            (Some(b), true) if b <= 16 => "int",
            (Some(b), false) if b <= 32 => "int",
            (Some(_), _) => "bigint",
            (None, _) => "int",
        }
        .to_string(),
        "decimal" => match (f.precision, f.scale) {
            (Some(p), Some(s)) => format!("decimal({p},{s})"),
            (Some(p), None) => format!("decimal({p})"),
            _ => "decimal".to_string(),
        },
        "float" => "float".to_string(),
        "string" => match f.length {
            Some(l) => format!("varchar({l})"),
            None => "text".to_string(),
        },
        "binary" => "blob".to_string(),
        "date" => "date".to_string(),
        "time" => "time".to_string(),
        "datetime" => if f.timezone == Some(true) {
            "timestamptz"
        } else {
            "timestamp"
        }
        .to_string(),
        "uuid" => "uuid".to_string(),
        "json" => "json".to_string(),
        "enum" => {
            let e = f.enum_ref.as_deref().unwrap_or("enum");
            name(
                m.enums
                    .get(e)
                    .and_then(|en| en.db_name.as_deref())
                    .unwrap_or(e),
            )
        }
        other => name(other),
    };
    ty
}

fn literal(l: &Literal) -> String {
    match l {
        Literal::Str(s) => quote(s),
        Literal::Bool(b) => b.to_string(),
        Literal::Int(i) => i.to_string(),
        Literal::Float(f) => f.to_string(),
    }
}

fn action(a: &str) -> String {
    a.replace('_', " ")
}

fn ref_line(
    id: &str,
    t: &Table,
    fk_id: &str,
    fk: &crate::model::ForeignKey,
    m: &Manifest,
) -> Option<String> {
    let parent = m.tables.get(&fk.references)?;
    if fk.fields.is_empty() {
        return None;
    }
    let parent_cols = if fk.references_fields.is_empty() {
        &parent.primary_key
    } else {
        &fk.references_fields
    };
    if parent_cols.len() != fk.fields.len() {
        return None;
    }
    let mut s = format!(
        "Ref {}: {}.{} > {}.{}",
        name(&format!("{id}_{}", fk.db_name.as_deref().unwrap_or(fk_id))),
        table_name(m, id),
        columns(t, &fk.fields),
        table_name(m, &fk.references),
        columns(parent, parent_cols),
    );
    let mut settings = Vec::new();
    if let Some(a) = &fk.on_delete {
        settings.push(format!("delete: {}", action(a)));
    }
    if let Some(a) = &fk.on_update {
        settings.push(format!("update: {}", action(a)));
    }
    if !settings.is_empty() {
        s.push_str(&format!(" [{}]", settings.join(", ")));
    }
    s.push('\n');
    Some(s)
}

/// A `TableGroup` for each Group that directly holds Tables, depth first.
fn collect_groups(groups: &IndexMap<String, Group>, m: &Manifest, out: &mut String) {
    for (gid, g) in groups {
        let tables: Vec<String> = m
            .tables
            .iter()
            .filter(|(_, t)| t.group.as_deref() == Some(gid.as_str()))
            .map(|(id, _)| table_name(m, id))
            .collect();
        if !tables.is_empty() {
            let title = g.display_name.as_deref().unwrap_or(gid);
            out.push_str(&format!("TableGroup {} {{\n", name(title)));
            for t in tables {
                out.push_str(&format!("  {t}\n"));
            }
            if let Some(c) = &g.comment {
                out.push_str(&format!("\n  Note: {}\n", quote(c)));
            }
            out.push_str("}\n");
        }
        collect_groups(&g.groups, m, out);
    }
}

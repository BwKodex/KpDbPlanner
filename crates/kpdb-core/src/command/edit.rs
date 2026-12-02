//! Format-preserving `toml_edit` helpers shared by the commands.

use toml_edit::{DocumentMut, Item, Table, Value};

use super::codes;
use crate::diagnostic::{Diagnostic, Severity};

pub(crate) fn diag(code: &'static str, message: String, id_path: Option<String>) -> Diagnostic {
    Diagnostic {
        severity: Severity::Error,
        code,
        message,
        file: None,
        line: None,
        id_path,
    }
}

pub(crate) fn unsupported(what: &str) -> Diagnostic {
    diag(
        codes::UNSUPPORTED_SHAPE,
        format!("cannot edit {what}: it is written in a form the editor does not handle (dotted or inline tables); edit the file by hand"),
        None,
    )
}

/// The standard table at `path`, if every step is a standard (`[a.b]`) table.
pub(crate) fn table_at_mut<'d>(doc: &'d mut DocumentMut, path: &[&str]) -> Option<&'d mut Table> {
    let mut t = doc.as_table_mut();
    for seg in path {
        t = t.get_mut(seg)?.as_table_mut()?;
    }
    Some(t)
}

/// Positioned tables of a document, in rendering order.
fn positioned(doc: &DocumentMut) -> Vec<Vec<String>> {
    fn go(t: &Table, path: &mut Vec<String>, out: &mut Vec<(usize, Vec<String>)>) {
        for (k, item) in t.iter() {
            if let Item::Table(sub) = item {
                path.push(k.to_string());
                if let Some(p) = sub.position() {
                    out.push((p, path.clone()));
                }
                go(sub, path, out);
                path.pop();
            }
        }
    }
    let mut out = Vec::new();
    go(doc.as_table(), &mut Vec::new(), &mut out);
    out.sort_by_key(|(p, _)| *p);
    out.into_iter().map(|(_, p)| p).collect()
}

/// Insert `new` as `parent_path.key`, creating missing implicit parents, and
/// give it a position right after the last table under the first of
/// `anchors` that has one (else at the end of the file). Positions are
/// renumbered so rendering order matches.
pub(crate) fn insert_table(
    doc: &mut DocumentMut,
    parent_path: &[&str],
    key: &str,
    new: Table,
    anchors: &[&[&str]],
) -> Result<(), Diagnostic> {
    insert_table_checked(doc, parent_path, key, new, anchors, false)
}

/// [`insert_table`]; `known_ends_cleanly` says the document is known to be
/// non-empty and to end with a newline (an earlier insert into it made it
/// so), which saves rendering the whole document to find out.
pub(crate) fn insert_table_checked(
    doc: &mut DocumentMut,
    parent_path: &[&str],
    key: &str,
    mut new: Table,
    anchors: &[&[&str]],
    known_ends_cleanly: bool,
) -> Result<(), Diagnostic> {
    let order = positioned(doc);
    let (first, ends_cleanly) = if known_ends_cleanly {
        (false, true)
    } else {
        let rendered = doc.to_string();
        (rendered.trim().is_empty(), rendered.ends_with('\n'))
    };
    if !first && !ends_cleanly {
        // a file without a final newline would run into the new header
        let trailing = doc.trailing().as_str().unwrap_or_default().to_string();
        doc.set_trailing(format!("{trailing}\n"));
    }
    // Walk/create the parents.
    let mut t = doc.as_table_mut();
    for seg in parent_path {
        if !t.contains_key(seg) {
            let mut p = Table::new();
            p.set_implicit(true);
            t.insert(seg, Item::Table(p));
        }
        t = match t.get_mut(seg).and_then(Item::as_table_mut) {
            Some(p) => p,
            None => return Err(unsupported(&format!("`{}`", parent_path.join(".")))),
        };
    }
    if t.is_dotted() {
        return Err(unsupported(&format!("`{}`", parent_path.join("."))));
    }
    // A table moved here keeps the comment lines that sat above its header.
    let kept = new
        .decor()
        .prefix()
        .and_then(|p| p.as_str())
        .filter(|p| p.contains('#'))
        .map(|p| p.trim_start_matches('\n').to_string());
    let lead = if first { "" } else { "\n" };
    new.decor_mut()
        .set_prefix(format!("{lead}{}", kept.unwrap_or_default()));
    t.insert(key, Item::Table(new));

    let mut full: Vec<String> = parent_path.iter().map(|s| s.to_string()).collect();
    full.push(key.to_string());
    let at = anchors
        .iter()
        .find_map(|a| {
            order
                .iter()
                .rposition(|p| p.iter().zip(a.iter()).all(|(x, y)| x == y) && p.len() >= a.len())
        })
        .map_or(order.len(), |i| i + 1);
    let mut order = order;
    order.insert(at, full);
    for (i, path) in order.iter().enumerate() {
        let refs: Vec<&str> = path.iter().map(String::as_str).collect();
        if let Some(t) = table_at_mut(doc, &refs) {
            t.set_position(i);
        }
    }
    Ok(())
}

/// [`insert_table`] for many tables at once: the document is read, checked
/// for its trailing newline and renumbered once, not once per table, so
/// inserting N tables costs O(N + size) instead of O(N * size). The tables go
/// in the given order, together, after the last table under the first of
/// `anchors` that has one (else at the end of the file).
pub(crate) fn insert_tables(
    doc: &mut DocumentMut,
    parent_path: &[&str],
    news: Vec<(String, Table)>,
    anchors: &[&[&str]],
) -> Result<(), Diagnostic> {
    if news.is_empty() {
        return Ok(());
    }
    let order = positioned(doc);
    let rendered = doc.to_string();
    let first = rendered.trim().is_empty();
    if !first && !rendered.ends_with('\n') {
        let trailing = doc.trailing().as_str().unwrap_or_default().to_string();
        doc.set_trailing(format!("{trailing}\n"));
    }
    let mut t = doc.as_table_mut();
    for seg in parent_path {
        if !t.contains_key(seg) {
            let mut p = Table::new();
            p.set_implicit(true);
            t.insert(seg, Item::Table(p));
        }
        t = match t.get_mut(seg).and_then(Item::as_table_mut) {
            Some(p) => p,
            None => return Err(unsupported(&format!("`{}`", parent_path.join(".")))),
        };
    }
    if t.is_dotted() {
        return Err(unsupported(&format!("`{}`", parent_path.join("."))));
    }
    let mut paths: Vec<Vec<String>> = Vec::with_capacity(news.len());
    for (i, (key, mut new)) in news.into_iter().enumerate() {
        let lead = if first && i == 0 { "" } else { "\n" };
        new.decor_mut().set_prefix(lead);
        t.insert(&key, Item::Table(new));
        let mut full: Vec<String> = parent_path.iter().map(|s| s.to_string()).collect();
        full.push(key);
        paths.push(full);
    }
    let at = anchors
        .iter()
        .find_map(|a| {
            order
                .iter()
                .rposition(|p| p.iter().zip(a.iter()).all(|(x, y)| x == y) && p.len() >= a.len())
        })
        .map_or(order.len(), |i| i + 1);
    let mut order = order;
    order.splice(at..at, paths);
    for (i, path) in order.iter().enumerate() {
        let refs: Vec<&str> = path.iter().map(String::as_str).collect();
        if let Some(t) = table_at_mut(doc, &refs) {
            t.set_position(i);
        }
    }
    Ok(())
}

/// Set `key` to `new`, keeping the old value's surrounding whitespace and
/// trailing comment when it existed.
pub(crate) fn set_value(t: &mut Table, key: &str, mut new: Value) {
    if let Some(Item::Value(old)) = t.get(key) {
        *new.decor_mut() = old.decor().clone();
    }
    t.insert(key, Item::Value(new));
}

//! Moving a TOML table with everything below it between documents.

use toml_edit::{DocumentMut, Item, Table};

use super::edit::{table_at_mut, unsupported};
use crate::diagnostic::Diagnostic;

/// A standard table and everything below it, flattened into header-by-header
/// tables in rendering order: (path relative to the root, table without its
/// sub-tables). Implicit, empty tables are left out (their children recreate
/// them). Sub-tables written as dotted keys stay inside their parent.
pub(crate) type Tree = Vec<(Vec<String>, Table)>;

fn min_position(t: &Table) -> usize {
    let mut best = t.position().unwrap_or(usize::MAX);
    for (_, item) in t.iter() {
        if let Item::Table(s) = item {
            best = best.min(min_position(s));
        }
    }
    best
}

fn flatten(mut t: Table, rel: &mut Vec<String>, out: &mut Tree) {
    let keys: Vec<String> = t
        .iter()
        .filter(|(_, i)| matches!(i, Item::Table(s) if !s.is_dotted()))
        .map(|(k, _)| k.to_string())
        .collect();
    let mut kids: Vec<(String, Table)> = Vec::new();
    for k in keys {
        if let Some(Item::Table(s)) = t.remove(&k) {
            kids.push((k, s));
        }
    }
    if !(t.is_implicit() && t.is_empty()) {
        out.push((rel.clone(), t));
    }
    kids.sort_by_key(|(_, s)| min_position(s));
    for (k, s) in kids {
        rel.push(k);
        flatten(s, rel, out);
        rel.pop();
    }
}

/// Remove the standard table at `parent_path.key` and return it flattened.
pub(crate) fn take_tree(
    doc: &mut DocumentMut,
    parent_path: &[&str],
    key: &str,
) -> Result<Tree, Diagnostic> {
    let parent = table_at_mut(doc, parent_path)
        .ok_or_else(|| unsupported(&format!("`{}`", parent_path.join("."))))?;
    match parent.remove(key) {
        Some(Item::Table(t)) => {
            let mut out = Vec::new();
            flatten(t, &mut Vec::new(), &mut out);
            Ok(out)
        }
        _ => Err(unsupported(&format!("`{}.{key}`", parent_path.join(".")))),
    }
}

/// Insert a [`Tree`] as `parent_path.key`; the root goes after the last table
/// under the first of `anchors` that has one.
pub(crate) fn put_tree(
    tx: &mut super::Tx<'_>,
    file: &str,
    parent_path: &[&str],
    key: &str,
    tree: Tree,
    anchors: &[&[&str]],
) -> Result<(), Diagnostic> {
    let mut root: Vec<&str> = parent_path.to_vec();
    root.push(key);
    for (rel, table) in tree {
        if rel.is_empty() {
            tx.insert_table(file, parent_path, key, table, anchors)?;
        } else {
            let mut parent = root.clone();
            parent.extend(rel[..rel.len() - 1].iter().map(String::as_str));
            let k = rel.last().expect("non-empty").as_str();
            tx.insert_table(file, &parent, k, table, &[&parent, &root])?;
        }
    }
    Ok(())
}

//! Group commands: add, edit, and delete (moving the contents to the parent
//! by default). A Group is a `[groups.<id>]` table in a single-file Project
//! and a directory with a `group.toml` in split storage (ADR 0008).

use indexmap::IndexMap;
use toml_edit::{value, DocumentMut, Table, Value};

use super::delete::delete_objects;
use super::edit::{diag, insert_table, table_at_mut, unsupported};
use super::field::set_or_remove;
use super::layout::rebase_layouts;
use super::move_object::move_object;
use super::tree::{put_tree, take_tree};
use super::{codes, Command, Tx};
use crate::diagnostic::Diagnostic;
use crate::model::Group;
use crate::split::GROUP_FILE;

/// Ids from the top Group down to `id`, or `None` when there is no such Group.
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

fn subtree_ids(g: &Group, out: &mut Vec<String>) {
    for (id, c) in &g.groups {
        out.push(id.clone());
        subtree_ids(c, out);
    }
}

fn group_chain(tx: &Tx<'_>, id: &str) -> Result<Vec<String>, Diagnostic> {
    chain(&tx.project().manifest.groups, id).ok_or_else(|| {
        diag(
            codes::NOT_FOUND,
            format!("no Group with Id `{id}`"),
            Some(id.to_string()),
        )
    })
}

/// `["groups", a, "groups", b, ...]` for the chain `[a, b, ...]`, ending at
/// the table of the last Group (or at the top `groups` table when empty).
fn toml_path(chain: &[String]) -> Vec<&str> {
    let mut p = vec!["groups"];
    for c in chain {
        p.push(c);
        p.push("groups");
    }
    // each Group table is `groups.<id>`; its children live in `...<id>.groups`
    p.pop();
    p
}

/// The path of the table holding the children of the Group at `chain`.
fn children_path(chain: &[String]) -> Vec<&str> {
    let mut p = vec!["groups"];
    for c in chain {
        p.push(c);
        p.push("groups");
    }
    p
}

fn dir_of(chain: &[String]) -> String {
    chain.join("/")
}

/// One attribute change of a Group. `None` removes it.
#[derive(Debug, Clone, PartialEq)]
pub enum GroupEdit {
    DisplayName(Option<String>),
    Comment(Option<String>),
    Color(Option<String>),
}

impl GroupEdit {
    fn key_and_value(&self) -> (&'static str, Option<Value>) {
        let s = |v: &Option<String>| v.as_deref().map(Value::from);
        match self {
            GroupEdit::DisplayName(v) => ("display_name", s(v)),
            GroupEdit::Comment(v) => ("comment", s(v)),
            GroupEdit::Color(v) => ("color", s(v)),
        }
    }
}

/// Add a Group under `parent` (`None`: the Project root).
#[derive(Debug, Clone)]
pub struct AddGroup {
    pub id: String,
    pub parent: Option<String>,
    pub display_name: Option<String>,
    pub comment: Option<String>,
    pub color: Option<String>,
}

impl Command for AddGroup {
    fn apply(&self, tx: &mut Tx<'_>) -> Result<Vec<String>, Diagnostic> {
        let m = &tx.project().manifest;
        let mut taken = m
            .objects()
            .iter()
            .map(|(i, _)| i.to_string())
            .collect::<Vec<_>>();
        for (gid, g) in &m.groups {
            taken.push(gid.clone());
            subtree_ids(g, &mut taken);
        }
        if taken.contains(&self.id) {
            return Err(diag(
                codes::ALREADY_EXISTS,
                format!("an Object or Group with Id `{}` already exists", self.id),
                Some(self.id.clone()),
            ));
        }
        let parent_chain = match &self.parent {
            Some(p) => group_chain(tx, p)?,
            None => Vec::new(),
        };
        let mut body = Table::new();
        let attrs = [
            ("display_name", &self.display_name),
            ("comment", &self.comment),
            ("color", &self.color),
        ];
        for (k, v) in attrs {
            if let Some(v) = v {
                body.insert(k, value(v.as_str()));
            }
        }
        if tx.is_split() {
            let mut full = parent_chain.clone();
            full.push(self.id.clone());
            let mut doc = DocumentMut::new();
            *doc.as_table_mut() = body;
            tx.create_file(&format!("{}/{GROUP_FILE}", dir_of(&full)), &doc.to_string())?;
        } else {
            let manifest = tx.manifest_file().to_string();
            let parent = children_path(&parent_chain);
            insert_table(tx.doc_mut(&manifest)?, &parent, &self.id, body, &[&parent])?;
        }
        tx.check_reserved(&self.id);
        Ok(vec![self.id.clone()])
    }
}

/// Change attributes of a Group. Its Id never changes.
#[derive(Debug, Clone)]
pub struct EditGroup {
    pub id: String,
    pub edits: Vec<GroupEdit>,
}

impl Command for EditGroup {
    fn apply(&self, tx: &mut Tx<'_>) -> Result<Vec<String>, Diagnostic> {
        let ch = group_chain(tx, &self.id)?;
        let t = if tx.is_split() {
            let doc = tx.doc_mut(&format!("{}/{GROUP_FILE}", dir_of(&ch)))?;
            Some(doc.as_table_mut())
        } else {
            let manifest = tx.manifest_file().to_string();
            table_at_mut(tx.doc_mut(&manifest)?, &toml_path(&ch))
        };
        let t = t.ok_or_else(|| unsupported(&format!("Group `{}`", self.id)))?;
        for e in &self.edits {
            let (k, v) = e.key_and_value();
            set_or_remove(t, k, v);
        }
        Ok(vec![self.id.clone()])
    }
}

/// What deleting a Group does with what is inside it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GroupContents {
    /// The default: Objects and child Groups move to the Group's parent.
    MoveToParent,
    /// Delete the Objects and child Groups too. Objects outside that still
    /// refer to them block the delete unless `remove_references`.
    Delete { remove_references: bool },
}

/// Delete a Group.
#[derive(Debug, Clone)]
pub struct DeleteGroup {
    pub id: String,
    pub contents: GroupContents,
}

impl Command for DeleteGroup {
    fn apply(&self, tx: &mut Tx<'_>) -> Result<Vec<String>, Diagnostic> {
        let ch = group_chain(tx, &self.id)?;
        let parent: Vec<String> = ch[..ch.len() - 1].to_vec();
        let parent_id = parent.last().cloned();
        let mut subtree = vec![self.id.clone()];
        let mut children: Vec<String> = Vec::new();
        {
            let mut g = &tx.project().manifest.groups;
            for c in &ch {
                let node = &g[c];
                if *c == self.id {
                    subtree_ids(node, &mut subtree);
                    children = node.groups.keys().cloned().collect();
                }
                g = &node.groups;
            }
        }
        let m = &tx.project().manifest;
        let objects_in = |ids: &[String]| -> Vec<String> {
            m.objects()
                .into_iter()
                .filter(|(id, _)| {
                    super::object::locate(m, id)
                        .and_then(|(_, g)| g)
                        .is_some_and(|g| ids.contains(&g))
                })
                .map(|(id, _)| id.to_string())
                .collect()
        };
        let mut changed = vec![self.id.clone()];
        match self.contents {
            GroupContents::MoveToParent => {
                let direct = objects_in(std::slice::from_ref(&self.id));
                for id in &direct {
                    move_object(tx, id, parent_id.as_deref())?;
                }
                changed.extend(direct);
                for child in &children {
                    if tx.is_split() {
                        let from = format!("{}/{child}/", dir_of(&ch));
                        let to = if parent.is_empty() {
                            format!("{child}/")
                        } else {
                            format!("{}/{child}/", dir_of(&parent))
                        };
                        for f in tx.files().into_iter().filter(|f| f.starts_with(&from)) {
                            let text = tx.file_text(&f).unwrap_or_default();
                            tx.remove_file(&f);
                            tx.create_file(&format!("{to}{}", &f[from.len()..]), &text)?;
                        }
                    } else {
                        let manifest = tx.manifest_file().to_string();
                        let from_parent = children_path(&ch);
                        let tree = take_tree(tx.doc_mut(&manifest)?, &from_parent, child)?;
                        let to_parent = children_path(&parent);
                        put_tree(
                            tx.doc_mut(&manifest)?,
                            &to_parent,
                            child,
                            tree,
                            &[&to_parent],
                        )?;
                    }
                    let active = tx.active_layout().map(String::from);
                    rebase_layouts(tx, child, parent_id.as_deref(), active.as_deref())?;
                    changed.push(child.clone());
                }
            }
            GroupContents::Delete { remove_references } => {
                let doomed = objects_in(&subtree);
                changed.extend(delete_objects(tx, &doomed, remove_references)?);
                changed.extend(subtree.iter().skip(1).cloned());
            }
        }
        // the Group itself (with, for Delete, everything below it)
        if tx.is_split() {
            let own = format!("{}/", dir_of(&ch));
            for f in tx.files().into_iter().filter(|f| f.starts_with(&own)) {
                tx.remove_file(&f);
            }
        } else {
            let manifest = tx.manifest_file().to_string();
            let from = children_path(&parent);
            let t = table_at_mut(tx.doc_mut(&manifest)?, &from)
                .ok_or_else(|| unsupported(&format!("Group `{}`", self.id)))?;
            t.remove(&self.id);
        }
        changed.sort();
        changed.dedup();
        Ok(changed)
    }
}

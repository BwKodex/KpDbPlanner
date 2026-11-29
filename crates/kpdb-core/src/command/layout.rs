//! Layout commands and the Session's view of Layouts.

use std::collections::BTreeMap;

use toml_edit::{DocumentMut, Table, Value};

use super::edit::{diag, insert_table, set_value, table_at_mut, unsupported};
use super::{codes as cmd_codes, Command, Session, Tx};
use crate::diagnostic::{Diagnostic, Severity};
use crate::layout::{self, codes, NodeKind, Resolved};
use crate::project::{Project, CURRENT_FORMAT_VERSION};

/// The Layout shown on open: the manifest's default, else `default` when
/// that file exists, else none (pure auto-placement).
pub(super) fn initial_layout(project: &Project, texts: &BTreeMap<String, String>) -> Option<String> {
    match &project.manifest.default_layout {
        Some(n) => Some(n.clone()),
        None => texts
            .contains_key(&layout::path_of("default"))
            .then(|| "default".to_string()),
    }
}

impl Session {
    /// The Layout the visualiser shows, if any.
    pub fn active_layout(&self) -> Option<&str> {
        self.active_layout.as_deref()
    }

    /// Show another Layout (or none). Writes nothing.
    pub fn set_active_layout(&mut self, name: Option<&str>) {
        self.active_layout = name.map(String::from);
    }

    /// Names of the Layout files the Session holds, sorted.
    pub fn layout_names(&self) -> Vec<String> {
        self.texts
            .keys()
            .filter_map(|p| layout::name_of(p))
            .map(String::from)
            .collect()
    }

    /// The Project arranged by the active Layout. Only that one file is
    /// parsed. Never fails: a Layout that does not parse gives
    /// auto-placement and a Diagnostic in `diagnostics`.
    pub fn layout(&self) -> Resolved {
        self.resolve_layout(self.active_layout.as_deref())
    }

    /// The Project arranged by the Layout `name` (`None`: auto-placement).
    pub fn resolve_layout(&self, name: Option<&str>) -> Resolved {
        let text = name.and_then(|n| self.texts.get(&layout::path_of(n)));
        let mut r = layout::resolve(self.project(), name, text.map(String::as_str));
        let mut diags = self.load_diags.clone();
        if let Some(n) = name {
            if text.is_none() && self.project().manifest.default_layout.as_deref() == Some(n) {
                diags.push(Diagnostic {
                    severity: Severity::Warning,
                    code: codes::MISSING,
                    message: format!(
                        "the default Layout `{n}` has no file; using automatic placement"
                    ),
                    file: Some(layout::path_of(n)),
                    line: None,
                    id_path: None,
                });
            }
        }
        diags.append(&mut r.diagnostics);
        r.diagnostics = diags;
        r
    }
}

fn check_name(name: &str) -> Result<(), Diagnostic> {
    if layout::valid_name(name) {
        Ok(())
    } else {
        Err(diag(
            codes::INVALID_NAME,
            format!("`{name}` is not a valid Layout name (lowercase letters, digits, `_` and `-`)"),
            None,
        ))
    }
}

/// What `id` is and its parent Group, or a not-found error.
fn locate(tx: &Tx<'_>, id: &str) -> Result<(NodeKind, Option<String>), Diagnostic> {
    layout::locate(&tx.project().manifest, id).ok_or_else(|| {
        diag(
            cmd_codes::NOT_FOUND,
            format!("no Group or Object with Id `{id}`"),
            Some(id.to_string()),
        )
    })
}

/// The document of Layout `name`, created when the file does not exist.
fn layout_doc<'t>(tx: &'t mut Tx<'_>, name: &str) -> Result<&'t mut DocumentMut, Diagnostic> {
    check_name(name)?;
    let initial = format!("format_version = {CURRENT_FORMAT_VERSION}\n");
    tx.doc_mut_or_new(&layout::path_of(name), &initial)
}

/// The entry table of `id`, created when missing.
fn entry_mut<'d>(doc: &'d mut DocumentMut, id: &str) -> Result<&'d mut Table, Diagnostic> {
    let exists = doc
        .get("entries")
        .and_then(|e| e.as_table_like())
        .is_some_and(|t| t.contains_key(id));
    if !exists {
        insert_table(doc, &["entries"], id, Table::new(), &[&["entries"]])?;
    }
    table_at_mut(doc, &["entries", id])
        .ok_or_else(|| unsupported(&format!("the Layout entry for `{id}`")))
}

/// Write a position (snapped to the grid) and the parent it is relative to.
fn write_position(t: &mut Table, parent: Option<&str>, x: i64, y: i64) {
    set_value(t, "parent", Value::from(parent.unwrap_or("")));
    set_value(t, "x", Value::from(layout::snap(x)));
    set_value(t, "y", Value::from(layout::snap(y)));
}

/// Set (or, for `false`, clear) a boolean entry key on every id. A Group's
/// anchor is always stored, so its entry gets the current position; an entry
/// left with no keys is removed.
fn set_flag(
    tx: &mut Tx<'_>,
    layout_name: &str,
    ids: &[String],
    key: &str,
    on: bool,
) -> Result<Vec<String>, Diagnostic> {
    let mut kinds = Vec::new();
    for id in ids {
        kinds.push(locate(tx, id)?);
    }
    let doc = layout_doc(tx, layout_name)?;
    // Where auto-placement puts each Group now, resolved before any change.
    let text = doc.to_string();
    let now = layout::resolve(tx.project(), Some(layout_name), Some(&text));
    let doc = layout_doc(tx, layout_name)?;
    for (id, (kind, parent)) in ids.iter().zip(kinds) {
        if !on && doc.get("entries").and_then(|e| e.get(id)).is_none() {
            continue;
        }
        let t = entry_mut(doc, id)?;
        if on {
            set_value(t, key, Value::from(true));
            if kind == NodeKind::Group && !(t.contains_key("x") && t.contains_key("y")) {
                let n = &now.nodes[id];
                write_position(t, parent.as_deref(), n.x, n.y);
            }
        } else {
            t.remove(key);
            if t.is_empty() {
                if let Some(entries) = table_at_mut(doc, &["entries"]) {
                    entries.remove(id);
                }
            }
        }
    }
    Ok(ids.to_vec())
}

/// Hide or show Groups and Objects in a Layout. Hiding a Group hides what
/// it contains.
#[derive(Debug, Clone)]
pub struct SetHidden {
    pub layout: String,
    pub ids: Vec<String>,
    pub hidden: bool,
}

impl SetHidden {
    pub fn new(layout: &str, ids: &[&str], hidden: bool) -> Self {
        SetHidden {
            layout: layout.into(),
            ids: ids.iter().map(|s| s.to_string()).collect(),
            hidden,
        }
    }
}

impl Command for SetHidden {
    fn apply(&self, tx: &mut Tx<'_>) -> Result<Vec<String>, Diagnostic> {
        set_flag(tx, &self.layout, &self.ids, "hidden", self.hidden)
    }
}

/// Collapse or expand Groups (to a tile) and Tables (to their header) in a
/// Layout.
#[derive(Debug, Clone)]
pub struct SetCollapsed {
    pub layout: String,
    pub ids: Vec<String>,
    pub collapsed: bool,
}

impl SetCollapsed {
    pub fn new(layout: &str, ids: &[&str], collapsed: bool) -> Self {
        SetCollapsed {
            layout: layout.into(),
            ids: ids.iter().map(|s| s.to_string()).collect(),
            collapsed,
        }
    }
}

impl Command for SetCollapsed {
    fn apply(&self, tx: &mut Tx<'_>) -> Result<Vec<String>, Diagnostic> {
        set_flag(tx, &self.layout, &self.ids, "collapsed", self.collapsed)
    }
}

/// Move a Group or Object in a Layout: `x` and `y` are relative to its
/// parent Group (a Group's own is its anchor) and are snapped to the grid.
/// Only this Layout's file changes. For a drag, apply with
/// [`Session::apply_coalescing`] and [`MoveNode::coalescing_key`].
#[derive(Debug, Clone)]
pub struct MoveNode {
    pub layout: String,
    pub id: String,
    pub x: i64,
    pub y: i64,
}

impl MoveNode {
    pub fn new(layout: &str, id: &str, x: i64, y: i64) -> Self {
        MoveNode {
            layout: layout.into(),
            id: id.into(),
            x,
            y,
        }
    }

    /// The key that makes the commands of one drag a single undo step.
    pub fn coalescing_key(&self) -> String {
        format!("move/{}", self.id)
    }
}

impl Command for MoveNode {
    fn apply(&self, tx: &mut Tx<'_>) -> Result<Vec<String>, Diagnostic> {
        let (_, parent) = locate(tx, &self.id)?;
        let doc = layout_doc(tx, &self.layout)?;
        write_position(entry_mut(doc, &self.id)?, parent.as_deref(), self.x, self.y);
        Ok(vec![self.id.clone()])
    }
}

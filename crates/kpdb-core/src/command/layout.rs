//! Layout commands and the Session's view of Layouts.

use std::collections::{BTreeMap, HashSet};

use toml_edit::{DocumentMut, Table, Value};

use super::edit::{diag, insert_table, insert_tables, set_value, table_at_mut, unsupported};
use super::{codes as cmd_codes, Command, Session, Tx};
use crate::diagnostic::{Diagnostic, Severity};
use crate::layout::{self, codes, NodeKind, Resolved};
use crate::project::{Project, CURRENT_FORMAT_VERSION};

/// The Layout shown on open: the manifest's default, else `default` when
/// that file exists, else none (pure auto-placement).
pub(super) fn initial_layout(
    project: &Project,
    texts: &BTreeMap<String, String>,
) -> Option<String> {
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
        let mut r = match (name, text) {
            (Some(n), Some(t)) => {
                let parsed = self.layout_cache.parse(&layout::path_of(n), t);
                layout::resolve_parsed(self.project(), name, parsed.as_ref())
            }
            _ => layout::resolve(self.project(), name, None),
        };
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
pub(super) fn locate(tx: &Tx<'_>, id: &str) -> Result<(NodeKind, Option<String>), Diagnostic> {
    layout::locate(&tx.project().manifest, id).ok_or_else(|| {
        diag(
            cmd_codes::NOT_FOUND,
            format!("no Group or Object with Id `{id}`"),
            Some(id.to_string()),
        )
    })
}

/// The document of Layout `name`, created when the file does not exist.
pub(super) fn layout_doc<'t>(
    tx: &'t mut Tx<'_>,
    name: &str,
) -> Result<&'t mut DocumentMut, Diagnostic> {
    check_name(name)?;
    let initial = format!("format_version = {CURRENT_FORMAT_VERSION}\n");
    tx.doc_mut_or_new(&layout::path_of(name), &initial)
}

/// The entry table of `id`, created when missing.
pub(super) fn entry_mut<'d>(
    doc: &'d mut DocumentMut,
    id: &str,
) -> Result<&'d mut Table, Diagnostic> {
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
pub(super) fn write_position(t: &mut Table, parent: Option<&str>, x: i64, y: i64) {
    set_value(t, "parent", Value::from(parent.unwrap_or("")));
    set_value(t, "x", Value::from(layout::snap(x)));
    set_value(t, "y", Value::from(layout::snap(y)));
}

/// Pin what auto-placement would otherwise shift, before a move writes its
/// entry.
///
/// An Object or Group with no entry in the Layout is auto-placed: laid out in
/// a grid after whatever has a stored position, and a Group's own position
/// follows from its slot among its siblings. Move one Table and the grid
/// closes over the gap (its siblings jump), and relative coordinates written
/// for a Group whose position is itself automatic move with the Group once
/// its contents change, so a Table dropped into such a Group lands somewhere
/// else. So the first time a move touches a Layout, everything auto-placed in
/// the affected places is written down where it is now: the children of each
/// Group in `around`, of their ancestors, and of the root. Nothing else moves
/// on screen, and the moved node lands exactly where it was put.
///
/// A Layout that stores every position (such as one from auto-arrange) has
/// nothing to pin, and this costs nothing but a parse that is cached.
/// Returns the Layout as resolved (see [`pin_auto_placed_in`]).
pub(super) fn pin_auto_placed(
    tx: &mut Tx<'_>,
    layout_name: &str,
    around: &[Option<String>],
) -> Result<Option<Resolved>, Diagnostic> {
    let parsed = parsed_layout(tx, layout_name)?;
    pin_auto_placed_in(tx, layout_name, around, &parsed)
}

/// The parsed Layout `name`: the cached parse of the committed file, or a
/// parse of the text as this command has changed it so far.
fn parsed_layout(
    tx: &mut Tx<'_>,
    name: &str,
) -> Result<std::sync::Arc<Result<layout::LayoutFile, Diagnostic>>, Diagnostic> {
    check_name(name)?;
    Ok(match tx.committed_layout(name) {
        Some(p) => p,
        None => {
            let text = layout_doc(tx, name)?.to_string();
            std::sync::Arc::new(layout::parse(&layout::path_of(name), &text))
        }
    })
}

/// [`pin_auto_placed`] for a Layout that is already parsed. Returns the Layout
/// as resolved *before* the pins were written, which is also how it resolves
/// after (pinning moves nothing), or `None` for an unreadable Layout.
pub(super) fn pin_auto_placed_in(
    tx: &mut Tx<'_>,
    layout_name: &str,
    around: &[Option<String>],
    parsed: &std::sync::Arc<Result<layout::LayoutFile, Diagnostic>>,
) -> Result<Option<Resolved>, Diagnostic> {
    // an unreadable Layout is left alone (it degrades to auto-placement)
    if parsed.as_ref().is_err() {
        return Ok(None);
    }
    let now = layout::resolve_parsed(tx.project(), Some(layout_name), parsed.as_ref());
    let mut scope: HashSet<Option<String>> = HashSet::from([None]);
    for p in around {
        let mut at = p.clone();
        while let Some(id) = at {
            if !scope.insert(Some(id.clone())) {
                break;
            }
            at = now.nodes.get(&id).and_then(|n| n.parent.clone());
        }
    }
    let pins: Vec<(String, Option<String>, i64, i64)> = now
        .nodes
        .values()
        .filter(|n| !n.stored && scope.contains(&n.parent))
        .map(|n| (n.id.clone(), n.parent.clone(), n.x, n.y))
        .collect();
    if pins.is_empty() {
        return Ok(Some(now));
    }
    let doc = layout_doc(tx, layout_name)?;
    // entries that only carry flags (hidden, collapsed, colour) get their position;
    // the rest are new, and go in together (inserting one by one re-reads the whole
    // file each time, which is quadratic for a Project with no Layout yet)
    let mut fresh: Vec<(String, Table)> = Vec::new();
    for (id, parent, x, y) in pins {
        let has_entry = doc
            .get("entries")
            .and_then(|e| e.as_table_like())
            .is_some_and(|t| t.contains_key(&id));
        if has_entry {
            write_position(entry_mut(doc, &id)?, parent.as_deref(), x, y);
        } else {
            let mut t = Table::new();
            write_position(&mut t, parent.as_deref(), x, y);
            fresh.push((id, t));
        }
    }
    insert_tables(doc, &["entries"], fresh, &[&["entries"]])?;
    Ok(Some(now))
}

/// Recompute the relative coordinates of `id` for a move into `new_group`
/// (`None`: the root), so it stays where it is on screen. Call it from any
/// command that changes an Object's or Group's parent, before or after the
/// membership edit (it reads the Project as it was before the command).
///
/// Every Layout that holds a position for `id` is rebased; `also` names a
/// Layout (normally the active one) that gets a position even if it had
/// none, so an auto-placed Object does not jump either. The new parent's own
/// position is taken as the Layout currently resolves it.
pub fn rebase_layouts(
    tx: &mut Tx<'_>,
    id: &str,
    new_group: Option<&str>,
    also: Option<&str>,
) -> Result<(), Diagnostic> {
    rebase_layouts_many(tx, &[id], new_group, also)
}

/// [`rebase_layouts`] for several Objects or Groups moving to the same
/// `new_group` in one command. Each Layout is serialised, parsed and
/// resolved once, however many Ids move (resolving cost 7-13 ms at
/// 5,000 Tables; doing it per Id made a 20-Table bulk move take 0.5 s), and
/// every Id's new relative position comes from that one resolution, so an
/// auto-placed Object that moves next to another one does not shift when the
/// other gets its stored position.
pub fn rebase_layouts_many(
    tx: &mut Tx<'_>,
    ids: &[&str],
    new_group: Option<&str>,
    also: Option<&str>,
) -> Result<(), Diagnostic> {
    let mut names: Vec<String> = tx
        .paths()
        .iter()
        .filter_map(|p| layout::name_of(p).map(String::from))
        .collect();
    if let Some(a) = also {
        check_name(a)?;
        if !names.iter().any(|n| n == a) {
            names.push(a.to_string());
        }
    }
    for name in names {
        let path = layout::path_of(&name);
        let parsed = match tx.committed_layout(&name) {
            Some(p) => p,
            None => {
                let text = layout_doc(tx, &name)?.to_string();
                std::sync::Arc::new(layout::parse(&path, &text))
            }
        };
        // an unreadable Layout is left alone
        let Ok(file) = parsed.as_ref() else { continue };
        let moving: Vec<&str> = ids
            .iter()
            .copied()
            .filter(|id| {
                also == Some(name.as_str())
                    || file
                        .entries
                        .get(*id)
                        .is_some_and(|e| e.x.is_some() && e.y.is_some())
            })
            .collect();
        if moving.is_empty() {
            continue;
        }
        // keep everything else where it is on screen, then work from that: pinning
        // moves nothing, so the Layout resolves the same before and after it
        let mut around: Vec<Option<String>> = vec![new_group.map(String::from)];
        for id in &moving {
            around.push(locate(tx, id)?.1);
        }
        let Some(now) = pin_auto_placed_in(tx, &name, &around, &parsed)? else {
            continue;
        };
        let anchor = new_group
            .and_then(|g| now.nodes.get(g))
            .map_or((0, 0), |g| (g.abs_x, g.abs_y));
        let positions: Vec<(&str, i64, i64)> = moving
            .into_iter()
            .filter_map(|id| {
                let me = now.nodes.get(id)?;
                Some((id, me.abs_x - anchor.0, me.abs_y - anchor.1))
            })
            .collect();
        let doc = layout_doc(tx, &name)?;
        for (id, x, y) in positions {
            write_position(entry_mut(doc, id)?, new_group, x, y);
        }
    }
    Ok(())
}

/// Move an Object into another Group (`None`: the root) without it jumping
/// on screen: its relative coordinates are recomputed in every Layout that
/// positions it, and in `layout` (the active one) even if it did not.
/// Objects only, and only in single-file Projects for now; a split Project
/// moves content between files, which the Group commands of #25 handle by
/// calling [`rebase_layouts`] themselves.
#[derive(Debug, Clone)]
pub struct MoveIntoGroup {
    pub id: String,
    pub group: Option<String>,
    pub layout: String,
}

impl MoveIntoGroup {
    pub fn new(id: &str, group: Option<&str>, layout: &str) -> Self {
        MoveIntoGroup {
            id: id.into(),
            group: group.map(String::from),
            layout: layout.into(),
        }
    }
}

impl Command for MoveIntoGroup {
    fn apply(&self, tx: &mut Tx<'_>) -> Result<Vec<String>, Diagnostic> {
        let (kind, _) = locate(tx, &self.id)?;
        let NodeKind::Object(kind) = kind else {
            return Err(diag(
                codes::CANNOT_MOVE,
                format!(
                    "`{}` is a Group; moving Groups is not supported here",
                    self.id
                ),
                Some(self.id.clone()),
            ));
        };
        if let Some(g) = &self.group {
            if !matches!(locate(tx, g)?, (NodeKind::Group, _)) {
                return Err(diag(
                    cmd_codes::NOT_FOUND,
                    format!("no Group with Id `{g}`"),
                    Some(g.clone()),
                ));
            }
        }
        if tx.is_split() {
            return Err(diag(
                codes::CANNOT_MOVE,
                "moving between Groups in a split Project is not supported yet".into(),
                Some(self.id.clone()),
            ));
        }
        rebase_layouts(tx, &self.id, self.group.as_deref(), Some(&self.layout))?;
        let manifest = tx.manifest_file().to_string();
        let t = table_at_mut(
            tx.doc_at(&manifest, &[kind.section(), &self.id])?,
            &[kind.section(), &self.id],
        )
        .ok_or_else(|| unsupported(&format!("`{}`", self.id)))?;
        match &self.group {
            Some(g) => set_value(t, "group", Value::from(g.as_str())),
            None => {
                t.remove("group");
            }
        }
        Ok(vec![self.id.clone()])
    }
}

/// Name the default Layout in the manifest (`None` removes the key). The
/// file need not exist yet; it is created by the first command that writes
/// to it.
#[derive(Debug, Clone)]
pub struct SetDefaultLayout {
    pub name: Option<String>,
}

impl SetDefaultLayout {
    pub fn new(name: Option<&str>) -> Self {
        SetDefaultLayout {
            name: name.map(String::from),
        }
    }
}

impl Command for SetDefaultLayout {
    fn apply(&self, tx: &mut Tx<'_>) -> Result<Vec<String>, Diagnostic> {
        if let Some(n) = &self.name {
            check_name(n)?;
        }
        let manifest = tx.manifest_file().to_string();
        let doc = tx.doc_at(&manifest, &["default_layout"])?;
        match &self.name {
            Some(n) => {
                if let Some(toml_edit::Item::Value(old)) = doc.get("default_layout") {
                    let mut v = Value::from(n.as_str());
                    *v.decor_mut() = old.decor().clone();
                    doc["default_layout"] = toml_edit::Item::Value(v);
                } else {
                    // after the other top-level scalars, before any table
                    doc.as_table_mut()
                        .insert("default_layout", toml_edit::value(n.as_str()));
                }
            }
            None => {
                doc.remove("default_layout");
            }
        }
        Ok(Vec::new())
    }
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
    // Where auto-placement puts each Group now, resolved before any change.
    // Only a Group that has no stored anchor yet needs it, and a Layout
    // normally stores every Group's anchor, so most commands skip the
    // resolution (about 10 ms at 5,000 Tables).
    let needs_anchor = |doc: &mut DocumentMut| {
        on && ids.iter().zip(&kinds).any(|(id, (kind, _))| {
            *kind == NodeKind::Group
                && !doc
                    .get("entries")
                    .and_then(|e| e.get(id))
                    .and_then(|e| e.as_table_like())
                    .is_some_and(|t| t.contains_key("x") && t.contains_key("y"))
        })
    };
    let doc = layout_doc(tx, layout_name)?;
    let now = if needs_anchor(doc) {
        let text = doc.to_string();
        Some(layout::resolve(
            tx.project(),
            Some(layout_name),
            Some(&text),
        ))
    } else {
        None
    };
    let doc = layout_doc(tx, layout_name)?;
    for (id, (kind, parent)) in ids.iter().zip(kinds) {
        if !on && doc.get("entries").and_then(|e| e.get(id)).is_none() {
            continue;
        }
        let t = entry_mut(doc, id)?;
        if on {
            set_value(t, key, Value::from(true));
            if kind == NodeKind::Group && !(t.contains_key("x") && t.contains_key("y")) {
                let n = &now
                    .as_ref()
                    .expect("resolved for a Group without an anchor")
                    .nodes[id];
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
        pin_auto_placed(tx, &self.layout, std::slice::from_ref(&parent))?;
        let doc = layout_doc(tx, &self.layout)?;
        write_position(entry_mut(doc, &self.id)?, parent.as_deref(), self.x, self.y);
        Ok(vec![self.id.clone()])
    }
}

//! Layouts: named files under `layouts/` that say how the Project is drawn
//! (ADR 0001, amended by ADR 0006 and ADR 0009).
//!
//! A Layout file holds entries keyed by Id:
//!
//! ```toml
//! format_version = 1
//!
//! [entries.invoice]
//! parent = "billing"   # the Group the x and y are relative to; "" is the root
//! x = 16
//! y = 40
//! hidden = true        # optional
//! collapsed = true     # optional
//! color = "teal"       # optional colour override
//! ```
//!
//! `x` and `y` are whole numbers relative to the parent Group's anchor (a
//! Group's own `x` and `y` is its anchor). Sizes are never stored: a Table's
//! height comes from its Fields and a Group's box is the padded bounding box
//! of its visible children. Objects without a position are auto-placed in a
//! grid, deterministically, and nothing is written for them.
//!
//! [`resolve`] turns a Project and (optionally) a Layout file's text into a
//! [`Resolved`] arrangement. It never fails: a Layout that does not parse
//! degrades to full auto-placement plus a Diagnostic.

use std::cell::{OnceCell, RefCell};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::sync::{Arc, Mutex};

use indexmap::IndexMap;
use serde::Deserialize;

use crate::command::IdReservations;
use crate::diagnostic::{Diagnostic, Severity};
use crate::model::{Extra, Manifest, ObjectKind};
use crate::project::{Project, CURRENT_FORMAT_VERSION};

/// The folder holding Layout files, relative to the Project folder.
pub const LAYOUT_DIR: &str = "layouts";
/// Coordinates are snapped to this grid when a command writes them.
pub const GRID: i64 = 8;

/// Diagnostic codes of Layouts (KP0850-KP0899).
pub mod codes {
    /// A Layout file could not be read or parsed; auto-placement is used.
    pub const BROKEN: &str = "KP0850";
    /// A Layout file has a Format version this build cannot read.
    pub const FORMAT_VERSION: &str = "KP0851";
    /// The default Layout named in the manifest has no file.
    pub const MISSING: &str = "KP0852";
    /// An Object or Group changed Group outside the app; its Layout
    /// coordinates are now read relative to the new parent (notice).
    pub const MEMBERSHIP_CHANGED: &str = "KP0853";
    /// A Layout name is not a valid file stem.
    pub const INVALID_NAME: &str = "KP0854";
    /// A move into a Group cannot be done (cycle, unsupported storage).
    pub const CANNOT_MOVE: &str = "KP0855";
}

/// Snap a coordinate to the grid (halves round up).
pub fn snap(v: i64) -> i64 {
    (v + GRID / 2).div_euclid(GRID) * GRID
}

/// A Layout name is a lowercase slug: letters, digits, `_` and `-`.
pub fn valid_name(name: &str) -> bool {
    crate::names::is_slug_strict(name)
}

/// Path of a named Layout, relative to the Project folder.
pub fn path_of(name: &str) -> String {
    format!("{LAYOUT_DIR}/{name}.toml")
}

/// The Layout name of a Project-relative path, if it is a Layout file.
pub fn name_of(path: &str) -> Option<&str> {
    path.strip_prefix("layouts/")?
        .strip_suffix(".toml")
        .filter(|n| !n.contains('/') && !n.is_empty())
}

/// One entry of a Layout file. Unknown keys are ignored.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct Entry {
    /// The Group `x` and `y` are relative to (`""`: the root). Absent: not
    /// recorded, so a change of Group cannot be noticed.
    pub parent: Option<String>,
    pub x: Option<i64>,
    pub y: Option<i64>,
    pub hidden: Option<bool>,
    pub collapsed: Option<bool>,
    pub color: Option<String>,
    /// A text colour set by hand (the label of a Group, the name of an
    /// Object); absent: chosen automatically for the fill.
    pub text_color: Option<String>,
    #[serde(flatten)]
    pub extra: Extra,
}

/// A parsed Layout file.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct LayoutFile {
    pub format_version: Option<u32>,
    #[serde(default)]
    pub entries: IndexMap<String, Entry>,
    #[serde(flatten)]
    pub extra: Extra,
}

fn diag(sev: Severity, code: &'static str, message: String, file: Option<&str>) -> Diagnostic {
    Diagnostic {
        severity: sev,
        code,
        message,
        file: file.map(String::from),
        line: None,
        id_path: None,
    }
}

/// Parse a Layout file. The error is a warning-level Diagnostic: a broken
/// Layout never blocks anything.
pub fn parse(path: &str, text: &str) -> Result<LayoutFile, Diagnostic> {
    let file: LayoutFile = toml_edit::de::from_str(text).map_err(|e| {
        let mut d = diag(
            Severity::Warning,
            codes::BROKEN,
            format!(
                "Layout `{path}` is unreadable ({}); using automatic placement",
                e.message().trim().replace('\n', "; ")
            ),
            Some(path),
        );
        d.line = e.span().map(|s| {
            text.as_bytes()[..s.start.min(text.len())]
                .iter()
                .filter(|&&b| b == b'\n')
                .count() as u32
                + 1
        });
        d
    })?;
    if file
        .format_version
        .is_some_and(|v| v > CURRENT_FORMAT_VERSION)
    {
        return Err(diag(
            Severity::Warning,
            codes::FORMAT_VERSION,
            format!(
                "Layout `{path}` has format_version {}, newer than this build reads ({CURRENT_FORMAT_VERSION}); using automatic placement",
                file.format_version.unwrap_or_default()
            ),
            Some(path),
        ));
    }
    Ok(file)
}

/// Read the text of every `layouts/*.toml`. Reading is all that happens
/// here; only the active Layout is ever parsed. A file that cannot be read
/// becomes a Diagnostic, never an error.
pub(crate) fn read_dir(dir: &Path) -> (BTreeMap<String, String>, Vec<Diagnostic>) {
    let mut texts = BTreeMap::new();
    let mut diags = Vec::new();
    let Ok(rd) = fs::read_dir(dir.join(LAYOUT_DIR)) else {
        return (texts, diags);
    };
    let mut names: Vec<String> = rd
        .filter_map(Result::ok)
        .filter(|e| e.path().is_file())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.ends_with(".toml") && !n.starts_with('.'))
        .collect();
    names.sort();
    for n in names {
        let rel = format!("{LAYOUT_DIR}/{n}");
        match fs::read_to_string(dir.join(&rel)) {
            Ok(t) => {
                texts.insert(rel, t);
            }
            Err(e) => diags.push(diag(
                Severity::Warning,
                codes::BROKEN,
                format!("Layout `{rel}` cannot be read ({e}); using automatic placement"),
                Some(&rel),
            )),
        }
    }
    (texts, diags)
}

// ---------------------------------------------------------------- sizes

const TABLE_W: i64 = 192;
const HEADER_H: i64 = 32;
const ROW_H: i64 = 24;
const PAD: i64 = 24;
const GAP: i64 = 32;
const TILE_W: i64 = 192;
const TILE_H: i64 = 96;

/// What a node is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NodeKind {
    Group,
    Object(ObjectKind),
}

/// An absolute rectangle: top-left and size.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub x: i64,
    pub y: i64,
    pub w: i64,
    pub h: i64,
}

/// One Group or Object in a resolved arrangement.
#[derive(Debug, Clone)]
pub struct Node {
    pub id: String,
    pub kind: NodeKind,
    /// The Group it is in; `None` is the Project root.
    pub parent: Option<String>,
    /// The anchor, relative to the parent's anchor.
    pub x: i64,
    pub y: i64,
    /// The anchor in canvas coordinates.
    pub abs_x: i64,
    pub abs_y: i64,
    /// The drawn box in canvas coordinates. For a Group it can differ from
    /// the anchor (children may sit at negative offsets).
    pub rect: Rect,
    /// Whether the position comes from the Layout file (else auto-placed).
    pub stored: bool,
    /// The entry's own flags.
    pub hidden: bool,
    pub collapsed: bool,
    /// Drawn at all: not hidden, and no hidden or collapsed ancestor.
    pub visible: bool,
    /// The Layout's colour override, as written.
    pub color: Option<String>,
    /// The Layout's text colour, as written (set by hand).
    pub text_color: Option<String>,
    /// The colour to draw with: the Layout's override, else the Group's own
    /// colour, else the parent's resolved colour lightened one step (see
    /// [`crate::color`]). Objects take their Group's colour as it is.
    pub resolved_color: Option<crate::color::Rgb>,
}

/// A Project arranged by a Layout.
#[derive(Debug, Clone)]
pub struct Resolved {
    /// The Layout used; `None` is pure auto-placement.
    pub layout: Option<String>,
    /// Every Group and Object, parents before their children.
    pub nodes: IndexMap<String, Node>,
    pub diagnostics: Vec<Diagnostic>,
}

impl Resolved {
    /// The children of a Group (`None`: the root), in drawing order.
    pub fn children(&self, parent: Option<&str>) -> Vec<&Node> {
        self.nodes
            .values()
            .filter(|n| n.parent.as_deref() == parent)
            .collect()
    }
}

fn object_group(m: &Manifest, id: &str, kind: ObjectKind) -> Option<String> {
    match kind {
        ObjectKind::Table => m.tables.get(id).and_then(|o| o.group.clone()),
        ObjectKind::View => m.views.get(id).and_then(|o| o.group.clone()),
        ObjectKind::Procedure => m.procedures.get(id).and_then(|o| o.group.clone()),
        ObjectKind::Trigger => m.triggers.get(id).and_then(|o| o.group.clone()),
        ObjectKind::Sequence => m.sequences.get(id).and_then(|o| o.group.clone()),
        ObjectKind::Enum => m.enums.get(id).and_then(|o| o.group.clone()),
    }
}

fn find_group(
    groups: &IndexMap<String, crate::model::Group>,
    id: &str,
    parent: Option<&str>,
) -> Option<Option<String>> {
    for (gid, g) in groups {
        if gid == id {
            return Some(parent.map(String::from));
        }
        if let Some(p) = find_group(&g.groups, id, Some(gid)) {
            return Some(p);
        }
    }
    None
}

/// What `id` is and the Group it is in (`None`: the root), or `None` when
/// there is no such Group or Object.
pub fn locate(m: &Manifest, id: &str) -> Option<(NodeKind, Option<String>)> {
    if let Some(p) = find_group(&m.groups, id, None) {
        return Some((NodeKind::Group, p));
    }
    let (_, kind) = m.objects().into_iter().find(|(oid, _)| *oid == id)?;
    let group = object_group(m, id, kind).filter(|g| find_group(&m.groups, g, None).is_some());
    Some((NodeKind::Object(kind), group))
}

/// Size of an Object derived from its content.
fn object_size(m: &Manifest, id: &str, kind: ObjectKind, collapsed: bool) -> (i64, i64) {
    let rows = match kind {
        ObjectKind::Table => m.tables.get(id).map_or(0, |t| t.fields.len() as i64),
        _ => 0,
    };
    if collapsed {
        (TABLE_W, HEADER_H)
    } else {
        (TABLE_W, HEADER_H + ROW_H * rows + GAP / 4)
    }
}

/// The working values of one node while arranging.
struct Item {
    kind: NodeKind,
    parent: Option<String>,
    x: i64,
    y: i64,
    /// Offset of the drawn box's top-left from the anchor.
    ox: i64,
    oy: i64,
    w: i64,
    h: i64,
    stored: bool,
    hidden: bool,
    collapsed: bool,
    color: Option<String>,
    text_color: Option<String>,
}

struct Arranger<'a> {
    m: &'a Manifest,
    entries: &'a IndexMap<String, Entry>,
    layout: &'a str,
    items: IndexMap<String, Item>,
    kids: BTreeMap<Option<String>, Vec<(String, NodeKind)>>,
    diags: Vec<Diagnostic>,
}

fn collect_groups(
    groups: &IndexMap<String, crate::model::Group>,
    parent: Option<&str>,
    kids: &mut BTreeMap<Option<String>, Vec<(String, NodeKind)>>,
) {
    for (id, g) in groups {
        kids.entry(parent.map(String::from))
            .or_default()
            .push((id.clone(), NodeKind::Group));
        collect_groups(&g.groups, Some(id), kids);
    }
}

impl Arranger<'_> {
    fn arrange(&mut self, parent: Option<&str>) {
        let list = self
            .kids
            .get(&parent.map(String::from))
            .cloned()
            .unwrap_or_default();
        // Children first, so Group sizes are known.
        for (id, kind) in &list {
            let entry = self.entries.get(id);
            let hidden = entry.and_then(|e| e.hidden).unwrap_or(false);
            let collapsed = entry.and_then(|e| e.collapsed).unwrap_or(false);
            let (w, h, ox, oy) = match kind {
                NodeKind::Group => {
                    self.arrange(Some(id));
                    self.group_box(id, collapsed)
                }
                NodeKind::Object(k) => {
                    let (w, h) = object_size(self.m, id, *k, collapsed);
                    (w, h, 0, 0)
                }
            };
            let stored_xy = entry.and_then(|e| Some((e.x?, e.y?)));
            if let (Some(e), Some(_)) = (entry, stored_xy) {
                let actual = parent.unwrap_or("");
                if e.parent.as_deref().is_some_and(|p| p != actual) {
                    let mut d = diag(
                        Severity::Warning,
                        codes::MEMBERSHIP_CHANGED,
                        format!(
                            "`{id}` is now in {} but Layout `{}` placed it relative to {}; its coordinates are read relative to the new parent",
                            describe(Some(actual)),
                            self.layout,
                            describe(e.parent.as_deref())
                        ),
                        Some(&path_of(self.layout)),
                    );
                    d.id_path = Some(id.clone());
                    self.diags.push(d);
                }
            }
            self.items.insert(
                id.clone(),
                Item {
                    kind: *kind,
                    parent: parent.map(String::from),
                    x: stored_xy.map_or(0, |p| p.0),
                    y: stored_xy.map_or(0, |p| p.1),
                    ox,
                    oy,
                    w,
                    h,
                    stored: stored_xy.is_some(),
                    hidden,
                    collapsed,
                    color: entry.and_then(|e| e.color.clone()),
                    text_color: entry.and_then(|e| e.text_color.clone()),
                },
            );
        }
        self.pack(&list);
    }

    /// Drawn box of a Group: the padded bounding box of its visible
    /// children, or a tile when collapsed or empty. Returns w, h, ox, oy.
    fn group_box(&self, id: &str, collapsed: bool) -> (i64, i64, i64, i64) {
        let tile = (TILE_W, TILE_H, 0, 0);
        if collapsed {
            return tile;
        }
        let kids = self.kids.get(&Some(id.to_string()));
        let mut bounds: Option<(i64, i64, i64, i64)> = None;
        for (kid, _) in kids.into_iter().flatten() {
            // Children are packed after their own arrange(), which runs
            // before this; positions of children are already final here.
            let it = &self.items[kid];
            if it.hidden {
                continue;
            }
            let (l, t) = (it.x + it.ox, it.y + it.oy);
            let b = bounds.get_or_insert((l, t, l + it.w, t + it.h));
            *b = (b.0.min(l), b.1.min(t), b.2.max(l + it.w), b.3.max(t + it.h));
        }
        match bounds {
            None => tile,
            Some((l, t, r, btm)) => (
                (r - l) + 2 * PAD,
                (btm - t) + 2 * PAD + HEADER_H,
                l - PAD,
                t - PAD - HEADER_H,
            ),
        }
    }

    /// Give every child without a stored position a grid slot, below the
    /// stored ones.
    fn pack(&mut self, list: &[(String, NodeKind)]) {
        let free: Vec<&String> = list
            .iter()
            .map(|(id, _)| id)
            .filter(|id| !self.items[*id].stored)
            .collect();
        if free.is_empty() {
            return;
        }
        let mut origin = (0, 0);
        let mut placed = list
            .iter()
            .map(|(id, _)| &self.items[id])
            .filter(|i| i.stored && !i.hidden);
        if let Some(first) = placed.next() {
            let mut b = (
                first.x + first.ox,
                first.y + first.oy,
                first.y + first.oy + first.h,
            );
            for i in placed {
                b = (b.0.min(i.x + i.ox), b.1, b.2.max(i.y + i.oy + i.h));
            }
            origin = (snap(b.0), snap(b.2 + GAP));
        }
        let cols = ceil_sqrt(free.len());
        let (mut cx, mut cy, mut row_h, mut in_row) = (origin.0, origin.1, 0, 0);
        for id in free.into_iter().cloned().collect::<Vec<_>>() {
            if in_row == cols {
                cx = origin.0;
                cy += row_h + GAP;
                row_h = 0;
                in_row = 0;
            }
            let it = self.items.get_mut(&id).expect("arranged above");
            it.x = cx - it.ox;
            it.y = cy - it.oy;
            cx += it.w + GAP;
            row_h = row_h.max(it.h);
            in_row += 1;
        }
    }

    fn emit(
        &self,
        parent: Option<&str>,
        at: (i64, i64),
        visible: bool,
        out: &mut IndexMap<String, Node>,
    ) {
        for (id, _) in self
            .kids
            .get(&parent.map(String::from))
            .into_iter()
            .flatten()
        {
            let it = &self.items[id];
            let (ax, ay) = (at.0 + it.x, at.1 + it.y);
            let vis = visible && !it.hidden;
            out.insert(
                id.clone(),
                Node {
                    id: id.clone(),
                    kind: it.kind,
                    parent: it.parent.clone(),
                    x: it.x,
                    y: it.y,
                    abs_x: ax,
                    abs_y: ay,
                    rect: Rect {
                        x: ax + it.ox,
                        y: ay + it.oy,
                        w: it.w,
                        h: it.h,
                    },
                    stored: it.stored,
                    hidden: it.hidden,
                    collapsed: it.collapsed,
                    visible: vis,
                    color: it.color.clone(),
                    text_color: it.text_color.clone(),
                    resolved_color: None,
                },
            );
            if it.kind == NodeKind::Group {
                self.emit(Some(id), (ax, ay), vis && !it.collapsed, out);
            }
        }
    }
}

fn describe(parent: Option<&str>) -> String {
    match parent {
        Some("") | None => "the Project root".to_string(),
        Some(g) => format!("Group `{g}`"),
    }
}

fn ceil_sqrt(n: usize) -> usize {
    let mut r = 0;
    while r * r < n {
        r += 1;
    }
    r.max(1)
}

/// Arrange `project` with the Layout `name`, whose file holds `text` (`None`
/// when there is no such file: everything is auto-placed).
pub fn resolve(project: &Project, name: Option<&str>, text: Option<&str>) -> Resolved {
    match (name, text) {
        (Some(n), Some(t)) => resolve_parsed(project, name, &parse(&path_of(n), t)),
        _ => resolve_parsed(project, name, &Ok(LayoutFile::default())),
    }
}

/// [`resolve`] with the Layout file already parsed (parsing a 5,000-entry
/// Layout costs about as much as arranging it, so callers that resolve the
/// same text again and again parse it once). A parse error gives
/// auto-placement and that Diagnostic, exactly as `resolve` does.
pub fn resolve_parsed(
    project: &Project,
    name: Option<&str>,
    parsed: &Result<LayoutFile, Diagnostic>,
) -> Resolved {
    let mut diagnostics = Vec::new();
    let empty = LayoutFile::default();
    let file = match parsed {
        Ok(f) => f,
        Err(d) => {
            diagnostics.push(d.clone());
            &empty
        }
    };
    let m = &project.manifest;
    let mut kids = BTreeMap::new();
    collect_groups(&m.groups, None, &mut kids);
    // asked once per Object: a set, not a scan of every Group (5,000 x 250)
    let group_ids: std::collections::HashSet<String> = kids
        .values()
        .flatten()
        .filter(|(_, k)| *k == NodeKind::Group)
        .map(|(gid, _)| gid.clone())
        .collect();
    for (id, kind) in m.objects() {
        let parent = object_group(m, id, kind).filter(|g| group_ids.contains(g));
        kids.entry(parent)
            .or_insert_with(Vec::new)
            .push((id.to_string(), NodeKind::Object(kind)));
    }
    let mut a = Arranger {
        m,
        entries: &file.entries,
        layout: name.unwrap_or(""),
        items: IndexMap::new(),
        kids,
        diags: Vec::new(),
    };
    a.arrange(None);
    let mut nodes = IndexMap::new();
    a.emit(None, (0, 0), true, &mut nodes);
    diagnostics.append(&mut a.diags);
    diagnostics.extend(crate::color::resolve_nodes(m, name, &mut nodes));
    Resolved {
        layout: name.map(String::from),
        nodes,
        diagnostics,
    }
}

// ------------------------------------------------------------- parse cache

/// The parsed form of the Layout file that was parsed last, kept between
/// calls. Parsing a 5,000-entry Layout takes about 7 ms, as long as
/// arranging it, and the canvas asks for the arranged Layout on every
/// change; a hit costs one comparison of the text (a few microseconds).
/// Holds one file: the active Layout is the only one the canvas draws.
#[derive(Default)]
pub struct LayoutCache {
    slot: Mutex<Option<CacheEntry>>,
}

struct CacheEntry {
    path: String,
    text: String,
    parsed: Arc<Result<LayoutFile, Diagnostic>>,
}

impl LayoutCache {
    /// [`parse`], remembered for the next call with the same `path` and `text`.
    pub fn parse(&self, path: &str, text: &str) -> Arc<Result<LayoutFile, Diagnostic>> {
        let mut slot = self.slot.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(e) = slot.as_ref() {
            if e.path == path && e.text == text {
                return e.parsed.clone();
            }
        }
        let parsed = Arc::new(parse(path, text));
        *slot = Some(CacheEntry {
            path: path.to_string(),
            text: text.to_string(),
            parsed: parsed.clone(),
        });
        parsed
    }
}

// ------------------------------------------------------- reservations

/// Where Layout files still refer to an Id: any entry keeps its Id
/// reserved, even after the Object is deleted. Parsed lazily, on the first
/// question, and leniently (a broken Layout reserves nothing).
pub struct LayoutReservations<'a> {
    texts: &'a BTreeMap<String, String>,
    index: OnceCell<BTreeMap<String, Vec<String>>>,
}

impl<'a> LayoutReservations<'a> {
    /// `texts` are the Project's files by relative path.
    pub fn new(texts: &'a BTreeMap<String, String>) -> Self {
        LayoutReservations {
            texts,
            index: OnceCell::new(),
        }
    }

    fn index(&self) -> &BTreeMap<String, Vec<String>> {
        self.index.get_or_init(|| {
            let mut idx: BTreeMap<String, Vec<String>> = BTreeMap::new();
            for (path, text) in self.texts {
                let Some(name) = name_of(path) else { continue };
                let Ok(doc) = text.parse::<toml_edit::DocumentMut>() else {
                    continue;
                };
                let Some(entries) = doc.get("entries").and_then(|e| e.as_table_like()) else {
                    continue;
                };
                for (id, _) in entries.iter() {
                    idx.entry(id.to_string())
                        .or_default()
                        .push(format!("Layout \"{name}\""));
                }
            }
            idx
        })
    }
}

impl IdReservations for LayoutReservations<'_> {
    fn references(&self, id: &str) -> Vec<String> {
        self.index().get(id).cloned().unwrap_or_default()
    }
}

/// The same reservations as [`LayoutReservations`], kept between commands
/// and updated one Layout file at a time, so a command does not parse every
/// Layout to ask whether an Id is still in use. A changed file is only
/// remembered (its text) until the first question about an Id: a drag
/// rewrites the Layout on every step and never asks, and parsing a
/// 5,000-entry Layout costs about 7 ms.
#[derive(Default)]
pub struct LayoutIndex {
    state: RefCell<IndexState>,
}

#[derive(Default)]
struct IndexState {
    by_file: BTreeMap<String, Vec<String>>,
    /// Id to (file path, description), in file path order.
    by_id: BTreeMap<String, Vec<(String, String)>>,
    /// Files changed since they were last indexed: the new text, or `None`
    /// when removed.
    pending: BTreeMap<String, Option<String>>,
}

impl IndexState {
    fn index_file(&mut self, path: &str, text: Option<&str>) {
        let Some(name) = name_of(path) else { return };
        if let Some(old) = self.by_file.remove(path) {
            for id in old {
                if let Some(list) = self.by_id.get_mut(&id) {
                    list.retain(|(p, _)| p != path);
                    if list.is_empty() {
                        self.by_id.remove(&id);
                    }
                }
            }
        }
        let Some(text) = text else { return };
        let Ok(doc) = text.parse::<toml_edit::DocumentMut>() else {
            return;
        };
        let Some(entries) = doc.get("entries").and_then(|e| e.as_table_like()) else {
            return;
        };
        let ids: Vec<String> = entries.iter().map(|(id, _)| id.to_string()).collect();
        for id in &ids {
            let list = self.by_id.entry(id.clone()).or_default();
            list.push((path.to_string(), format!("Layout \"{name}\"")));
            list.sort();
        }
        self.by_file.insert(path.to_string(), ids);
    }

    fn flush(&mut self) {
        for (path, text) in std::mem::take(&mut self.pending) {
            self.index_file(&path, text.as_deref());
        }
    }
}

impl LayoutIndex {
    pub fn build(texts: &BTreeMap<String, String>) -> LayoutIndex {
        let mut ix = LayoutIndex::default();
        for (path, text) in texts {
            ix.update_file(path, Some(text));
        }
        ix
    }

    /// A file changed (`Some` text), appeared or was removed (`None`). Files
    /// that are not Layouts are ignored; a Layout that does not parse
    /// reserves nothing.
    pub fn update_file(&mut self, path: &str, text: Option<&str>) {
        if name_of(path).is_none() {
            return;
        }
        self.state
            .get_mut()
            .pending
            .insert(path.to_string(), text.map(String::from));
    }
}

impl IdReservations for LayoutIndex {
    fn references(&self, id: &str) -> Vec<String> {
        let mut st = self.state.borrow_mut();
        st.flush();
        st.by_id
            .get(id)
            .map(|l| l.iter().map(|(_, d)| d.clone()).collect())
            .unwrap_or_default()
    }
}

/// Both Layouts and another source of reservations (Baselines).
pub(crate) struct Both<'a>(pub &'a dyn IdReservations, pub &'a dyn IdReservations);

impl IdReservations for Both<'_> {
    fn references(&self, id: &str) -> Vec<String> {
        let mut r = self.0.references(id);
        r.extend(self.1.references(id));
        r
    }
}

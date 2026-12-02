//! Lossless conversion between single-file and split storage.
//!
//! Both directions edit the TOML documents with `toml_edit`, so comments and
//! key order inside every table survive. What a conversion normalises:
//!
//! * the file is laid out as root keys, Groups depth-first, then Object
//!   sections in kind order (a file already in that layout comes back
//!   byte-for-byte);
//! * `group = "id"` is written as the first key of an Object's table;
//! * a comment between a Group's `[groups.x]` header and its first key moves
//!   above the header.
//!
//! The order of Groups and Objects is the one thing a directory tree cannot
//! express on its own, so converting to split writes an `[order]` table in
//! `kpdb.toml` for exactly the lists whose directory-walk order would differ.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use toml_edit::{Array, DocumentMut, Item, Table, Value};

use crate::diagnostic::Diagnostic;
use crate::model::{Group, ObjectKind};
use crate::project::{self, MANIFEST_FILE};
use crate::split::{is_split, GROUP_FILE, ORDER_KEY};

/// Which storage form to convert to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Storage {
    Single,
    Split,
}

#[derive(Debug)]
pub enum ConvertError {
    /// The Project has errors; nothing was changed.
    Invalid(Vec<Diagnostic>),
    /// Already in the requested form, or another reason not to convert.
    Refused(String),
    Io(String),
}

/// Files touched by a conversion, relative to the Project folder.
#[derive(Debug, Default)]
pub struct Report {
    pub written: Vec<String>,
    pub removed: Vec<String>,
}

fn io<T>(r: std::io::Result<T>, what: &str) -> Result<T, ConvertError> {
    r.map_err(|e| ConvertError::Io(format!("{what}: {e}")))
}

/// Convert the Project at `path` (folder or manifest file) to `to`.
pub fn convert(path: &Path, to: Storage) -> Result<Report, ConvertError> {
    let (dir, manifest) = if path.is_dir() {
        (path.to_path_buf(), path.join(MANIFEST_FILE))
    } else {
        (
            path.parent()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or(Path::new("."))
                .to_path_buf(),
            path.to_path_buf(),
        )
    };
    let split = is_split(&dir);
    match (to, split) {
        (Storage::Split, true) => {
            return Err(ConvertError::Refused("Project is already split".into()))
        }
        (Storage::Single, false) => {
            return Err(ConvertError::Refused(
                "Project is already a single file".into(),
            ))
        }
        _ => {}
    }
    let opened = project::open(&manifest);
    if opened.has_errors() {
        return Err(ConvertError::Invalid(opened.diagnostics));
    }
    let Some(project) = opened.project else {
        return Err(ConvertError::Invalid(opened.diagnostics));
    };
    let m = &project.manifest;
    match to {
        Storage::Split => to_split(&dir, &manifest, m),
        Storage::Single => to_single(&dir, &manifest, m),
    }
}

/// A file's text with LF line breaks, and the style it was written in (the
/// TOML library works on LF; conversion writes every file in the manifest's
/// style so a CRLF Project stays CRLF).
fn read_lf(path: &Path) -> std::io::Result<(String, crate::eol::Eol)> {
    let raw = fs::read_to_string(path)?;
    Ok((
        crate::eol::normalize(&raw).into_owned(),
        crate::eol::detect(&raw),
    ))
}

fn parse(src: &str, what: &str) -> Result<DocumentMut, ConvertError> {
    src.parse::<DocumentMut>()
        .map_err(|e| ConvertError::Io(format!("{what}: {e}")))
}

fn strip_leading_blank(s: &str) -> String {
    let mut rest = s;
    while let Some(nl) = rest.find('\n') {
        if rest[..nl].trim().is_empty() {
            rest = &rest[nl + 1..];
        } else {
            break;
        }
    }
    rest.to_string()
}

fn ensure_blank_before(s: &str) -> String {
    if s.starts_with('\n') {
        s.to_string()
    } else {
        format!("\n{s}")
    }
}

fn table_prefix(t: &Table) -> String {
    t.decor()
        .prefix()
        .and_then(|p| p.as_str())
        .unwrap_or("")
        .to_string()
}

fn key_prefix(t: &Table, key: &str) -> String {
    t.key(key)
        .and_then(|k| k.leaf_decor().prefix())
        .and_then(|p| p.as_str())
        .unwrap_or("")
        .to_string()
}

fn first_value_key(t: &Table) -> Option<String> {
    t.iter()
        .find(|(_, i)| i.is_value())
        .map(|(k, _)| k.to_string())
}

// ---- table positions: toml_edit renders tables sorted by `position` ----

fn collect_positions(t: &Table, out: &mut Vec<usize>) {
    if let Some(p) = t.position() {
        out.push(p);
    }
    for (_, item) in t.iter() {
        match item {
            Item::Table(c) => collect_positions(c, out),
            Item::ArrayOfTables(a) => a.iter().for_each(|c| collect_positions(c, out)),
            _ => {}
        }
    }
}

fn apply_positions(t: &mut Table, olds: &[usize], base: usize) {
    if let Some(p) = t.position() {
        if let Ok(rank) = olds.binary_search(&p) {
            t.set_position(base + rank);
        }
    }
    for (_, item) in t.iter_mut() {
        match item {
            Item::Table(c) => apply_positions(c, olds, base),
            Item::ArrayOfTables(a) => a.iter_mut().for_each(|c| apply_positions(c, olds, base)),
            _ => {}
        }
    }
}

/// Give `t` and its nested tables fresh consecutive positions from `*next`,
/// keeping their relative order. A header-less `t` is placed first.
fn renumber(t: &mut Table, next: &mut usize) {
    let mut olds = Vec::new();
    collect_positions(t, &mut olds);
    olds.sort_unstable();
    olds.dedup();
    let lead = usize::from(t.position().is_none());
    let base = *next + lead;
    *next = base + olds.len();
    apply_positions(t, &olds, base);
    if lead == 1 {
        t.set_position(base - 1);
    }
}

fn max_position(t: &Table) -> usize {
    let mut v = Vec::new();
    collect_positions(t, &mut v);
    v.into_iter().max().map_or(0, |m| m + 1)
}

/// Strip leading blank lines from whatever renders first in `doc`.
fn strip_first_prefix(doc: &mut DocumentMut) {
    let root = doc.as_table_mut();
    if let Some(k) = first_value_key(root) {
        let p = strip_leading_blank(&key_prefix(root, &k));
        if let Some(mut key) = root.key_mut(&k) {
            key.leaf_decor_mut().set_prefix(p);
        }
        return;
    }
    let mut ps = Vec::new();
    collect_positions(root, &mut ps);
    let Some(min) = ps.into_iter().min() else {
        return;
    };
    fn go(t: &mut Table, min: usize) -> bool {
        if t.position() == Some(min) {
            let p = strip_leading_blank(&table_prefix(t));
            t.decor_mut().set_prefix(p);
            return true;
        }
        for (_, item) in t.iter_mut() {
            if let Item::Table(c) = item {
                if go(c, min) {
                    return true;
                }
            }
        }
        false
    }
    go(root, min);
}

// ---- single -> split ----

struct GroupOut {
    path: Vec<String>,
    doc: DocumentMut,
}

/// Take a Group's table apart: its own attributes become a document, its
/// sub-Groups are collected (depth-first) into `out`.
fn take_groups(
    groups: Item,
    parent: &[String],
    out: &mut Vec<GroupOut>,
    id_path: &mut HashMap<String, Vec<String>>,
) -> Result<(), ConvertError> {
    let Ok(table) = groups.into_table() else {
        return Err(ConvertError::Io("`groups` is not a table".into()));
    };
    for (id, item) in table {
        let Ok(mut gt) = item.into_table() else {
            return Err(ConvertError::Io(format!("group `{id}` is not a table")));
        };
        let mut path = parent.to_vec();
        path.push(id.to_string());
        let sub = gt.remove("groups");
        let prefix = strip_leading_blank(&table_prefix(&gt));
        let mut doc = DocumentMut::new();
        gt.decor_mut().set_prefix("");
        gt.set_implicit(false);
        let first = first_value_key(&gt);
        // The document's root must not keep the position of the group's header
        // in the manifest: a header that came after the Objects (a Group added
        // later) would render the group's own keys after their tables, inside
        // the last of them. Move the entries into a fresh, position-free root.
        let mut root = Table::new();
        let names: Vec<String> = gt.iter().map(|(k, _)| k.to_string()).collect();
        for name in names {
            if let Some((key, item)) = gt.remove_entry(&name) {
                root.insert_formatted(&key, item);
            }
        }
        *doc.as_table_mut() = root;
        match first {
            Some(k) => {
                let p = format!("{prefix}{}", key_prefix(doc.as_table(), &k));
                if let Some(mut key) = doc.as_table_mut().key_mut(&k) {
                    key.leaf_decor_mut().set_prefix(p);
                }
            }
            None => doc.set_trailing(prefix),
        }
        id_path.insert(id.to_string(), path.clone());
        out.push(GroupOut {
            path: path.clone(),
            doc,
        });
        if let Some(sub) = sub {
            take_groups(sub, &path, out, id_path)?;
        }
    }
    Ok(())
}

fn object_group(item: &Item) -> Option<String> {
    item.as_table_like()?
        .get("group")?
        .as_str()
        .map(String::from)
}

fn to_split(
    dir: &Path,
    manifest_path: &Path,
    m: &crate::model::Manifest,
) -> Result<Report, ConvertError> {
    let (src, eol) = io(read_lf(manifest_path), "read manifest")?;
    let mut doc = parse(&src, "manifest")?;
    let mut groups: Vec<GroupOut> = Vec::new();
    let mut id_path = HashMap::new();
    if let Some(g) = doc.as_table_mut().remove("groups") {
        take_groups(g, &[], &mut groups, &mut id_path)?;
    }
    let by_path: HashMap<Vec<String>, usize> = groups
        .iter()
        .enumerate()
        .map(|(i, g)| (g.path.clone(), i))
        .collect();

    // Move each Object into its Group's document.
    for kind in ObjectKind::ALL {
        let sec = kind.section();
        let ids: Vec<String> = match doc.get(sec).and_then(Item::as_table_like) {
            Some(t) => t.iter().map(|(k, _)| k.to_string()).collect(),
            None => continue,
        };
        for id in ids {
            let Some(gid) = doc.get(sec).and_then(|s| s.get(&id)).and_then(object_group) else {
                continue;
            };
            let Some(&gi) = id_path.get(&gid).and_then(|p| by_path.get(p)) else {
                continue;
            };
            let section = doc
                .as_table_mut()
                .get_mut(sec)
                .and_then(Item::as_table_mut)
                .ok_or_else(|| ConvertError::Io(format!("`{sec}` is not a table")))?;
            let (key, mut item) = section.remove_entry(&id).expect("listed above");
            if let Some(t) = item.as_table_like_mut() {
                t.remove("group");
            }
            let dest = groups[gi]
                .doc
                .as_table_mut()
                .entry(sec)
                .or_insert_with(|| {
                    let mut t = Table::new();
                    t.set_implicit(true);
                    Item::Table(t)
                })
                .as_table_mut()
                .ok_or_else(|| ConvertError::Io(format!("`{sec}` is not a table")))?;
            dest.insert_formatted(&key, item);
        }
    }

    // `[order]` for any list the directory walk would not reproduce.
    let mut order = Table::new();
    let default_groups = default_group_order(&m.groups);
    let wanted_groups = declared_group_order(&m.groups);
    if default_groups != wanted_groups {
        order.insert("groups", string_array(&wanted_groups));
    }
    for kind in ObjectKind::ALL {
        let wanted: Vec<String> = m.ids(kind).iter().map(|s| s.to_string()).collect();
        let root: Vec<String> = m
            .ids(kind)
            .iter()
            .filter(|id| object_in_root(m, kind, id))
            .map(|s| s.to_string())
            .collect();
        let mut default = root;
        for p in &default_groups {
            default.extend(
                wanted
                    .iter()
                    .filter(|id| group_of(m, kind, id).is_some_and(|g| path_of(m, g) == *p))
                    .cloned(),
            );
        }
        if default != wanted {
            order.insert(kind.section(), string_array(&wanted));
        }
    }

    let mut report = Report::default();
    let mut files: Vec<(PathBuf, String, String)> = Vec::new();
    for mut g in groups {
        strip_first_prefix(&mut g.doc);
        let rel = format!("{}/{GROUP_FILE}", g.path.join("/"));
        files.push((dir.join(&rel), rel, g.doc.to_string()));
    }
    if !order.is_empty() {
        order.decor_mut().set_prefix("\n");
        order.set_position(max_position(doc.as_table()));
        doc.as_table_mut().insert(ORDER_KEY, Item::Table(order));
    }
    let manifest_name = manifest_path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| MANIFEST_FILE.into());
    files.push((manifest_path.to_path_buf(), manifest_name, doc.to_string()));

    for (path, rel, content) in files {
        if let Some(parent) = path.parent() {
            io(fs::create_dir_all(parent), "create directory")?;
        }
        io(
            fs::write(&path, crate::eol::encode(&content, eol)),
            &format!("write {rel}"),
        )?;
        report.written.push(rel);
    }
    Ok(report)
}

fn string_array(items: &[String]) -> Item {
    let mut a = Array::new();
    for i in items {
        a.push(i.as_str());
    }
    Item::Value(Value::Array(a))
}

/// Group paths ("a", "a/b") depth-first, siblings in declared order.
fn declared_group_order(groups: &indexmap::IndexMap<String, Group>) -> Vec<String> {
    fn go(
        groups: &indexmap::IndexMap<String, Group>,
        prefix: &str,
        sort: bool,
        out: &mut Vec<String>,
    ) {
        let mut ids: Vec<&String> = groups.keys().collect();
        if sort {
            ids.sort();
        }
        for id in ids {
            let path = if prefix.is_empty() {
                id.clone()
            } else {
                format!("{prefix}/{id}")
            };
            out.push(path.clone());
            go(&groups[id].groups, &path, sort, out);
        }
    }
    let mut out = Vec::new();
    go(groups, "", false, &mut out);
    out
}

/// The same, with siblings alphabetical: what a directory walk produces.
fn default_group_order(groups: &indexmap::IndexMap<String, Group>) -> Vec<String> {
    fn go(groups: &indexmap::IndexMap<String, Group>, prefix: &str, out: &mut Vec<String>) {
        let mut ids: Vec<&String> = groups.keys().collect();
        ids.sort();
        for id in ids {
            let path = if prefix.is_empty() {
                id.clone()
            } else {
                format!("{prefix}/{id}")
            };
            out.push(path.clone());
            go(&groups[id].groups, &path, out);
        }
    }
    let mut out = Vec::new();
    go(groups, "", &mut out);
    out
}

fn group_of<'a>(m: &'a crate::model::Manifest, kind: ObjectKind, id: &str) -> Option<&'a str> {
    match kind {
        ObjectKind::Table => m.tables.get(id)?.group.as_deref(),
        ObjectKind::View => m.views.get(id)?.group.as_deref(),
        ObjectKind::Procedure => m.procedures.get(id)?.group.as_deref(),
        ObjectKind::Trigger => m.triggers.get(id)?.group.as_deref(),
        ObjectKind::Sequence => m.sequences.get(id)?.group.as_deref(),
        ObjectKind::Enum => m.enums.get(id)?.group.as_deref(),
    }
}

fn object_in_root(m: &crate::model::Manifest, kind: ObjectKind, id: &str) -> bool {
    group_of(m, kind, id).is_none()
}

/// The "a/b" path of a Group Id (Ids are unique, so the first match is it).
fn path_of(m: &crate::model::Manifest, gid: &str) -> String {
    fn go(groups: &indexmap::IndexMap<String, Group>, gid: &str, prefix: &str) -> Option<String> {
        for (id, g) in groups {
            let path = if prefix.is_empty() {
                id.clone()
            } else {
                format!("{prefix}/{id}")
            };
            if id == gid {
                return Some(path);
            }
            if let Some(p) = go(&g.groups, gid, &path) {
                return Some(p);
            }
        }
        None
    }
    go(&m.groups, gid, "").unwrap_or_default()
}

// ---- split -> single ----

type Pool = HashMap<(&'static str, String), (toml_edit::Key, Item)>;

fn to_single(
    dir: &Path,
    manifest_path: &Path,
    m: &crate::model::Manifest,
) -> Result<Report, ConvertError> {
    let (src, eol) = io(read_lf(manifest_path), "read manifest")?;
    let mut doc = parse(&src, "manifest")?;
    doc.as_table_mut().remove(ORDER_KEY);
    let mut pool: Pool = HashMap::new();
    let mut report = Report::default();
    let mut removed_dirs: Vec<PathBuf> = Vec::new();

    // Root Objects leave their sections to be re-inserted in merged order.
    for kind in ObjectKind::ALL {
        let sec = kind.section();
        if let Some(section) = doc.as_table_mut().get_mut(sec).and_then(Item::as_table_mut) {
            let ids: Vec<String> = section.iter().map(|(k, _)| k.to_string()).collect();
            for id in ids {
                if let Some(entry) = section.remove_entry(&id) {
                    pool.insert((sec, id), entry);
                }
            }
        }
    }

    let mut next = 0usize;
    // Anything else at the root (extra tables) keeps its place, first.
    let mut extras: Vec<String> = doc
        .as_table()
        .iter()
        .filter(|(_, i)| i.is_table())
        .map(|(k, _)| k.to_string())
        .collect();
    extras.sort_by_key(|k| {
        let mut v = Vec::new();
        if let Some(t) = doc.get(k).and_then(Item::as_table) {
            collect_positions(t, &mut v);
        }
        v.into_iter().min().unwrap_or(0)
    });
    for k in &extras {
        if let Some(t) = doc.as_table_mut().get_mut(k).and_then(Item::as_table_mut) {
            renumber(t, &mut next);
        }
    }

    let groups_item = build_groups(
        dir,
        &m.groups,
        &[],
        &mut pool,
        &mut next,
        &mut report,
        &mut removed_dirs,
    )?;
    if let Some(g) = groups_item {
        doc.as_table_mut().insert("groups", Item::Table(g));
    }

    for kind in ObjectKind::ALL {
        let sec = kind.section();
        for id in m.ids(kind) {
            let Some((key, mut item)) = pool.remove(&(sec, id.to_string())) else {
                continue;
            };
            if let Some(t) = item.as_table_mut() {
                t.set_implicit(false);
                renumber(t, &mut next);
            }
            let section = doc
                .as_table_mut()
                .entry(sec)
                .or_insert_with(|| {
                    let mut t = Table::new();
                    t.set_implicit(true);
                    Item::Table(t)
                })
                .as_table_mut()
                .ok_or_else(|| ConvertError::Io(format!("`{sec}` is not a table")))?;
            section.insert_formatted(&key, item);
        }
    }

    io(
        fs::write(manifest_path, crate::eol::encode(&doc.to_string(), eol)),
        "write manifest",
    )?;
    report.written.insert(
        0,
        manifest_path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| MANIFEST_FILE.into()),
    );
    // Remove the Group files, then each Group directory that is now empty
    // (deepest first). Other files in a Group directory are left alone.
    for d in removed_dirs.iter() {
        let _ = fs::remove_dir(d);
    }
    Ok(report)
}

/// Build the `groups` table (and move each Group's Objects into `pool`).
fn build_groups(
    dir: &Path,
    groups: &indexmap::IndexMap<String, Group>,
    parent: &[String],
    pool: &mut Pool,
    next: &mut usize,
    report: &mut Report,
    removed_dirs: &mut Vec<PathBuf>,
) -> Result<Option<Table>, ConvertError> {
    if groups.is_empty() {
        return Ok(None);
    }
    let mut out = Table::new();
    out.set_implicit(true);
    for (id, g) in groups {
        let mut path = parent.to_vec();
        path.push(id.clone());
        let gdir = path.iter().fold(dir.to_path_buf(), |p, s| p.join(s));
        let file = gdir.join(GROUP_FILE);
        let rel = format!("{}/{GROUP_FILE}", path.join("/"));
        let (text, _) = io(read_lf(&file), &format!("read {rel}"))?;
        let mut gdoc = parse(&text, &rel)?;

        // The Group's own attributes become `[groups.<id>]`.
        let mut gt = Table::new();
        let root = gdoc.as_table_mut();
        let prefix: String;
        if let Some(k) = first_value_key(root) {
            prefix = key_prefix(root, &k);
            if let Some(mut key) = root.key_mut(&k) {
                key.leaf_decor_mut().set_prefix("");
            }
        } else {
            prefix = gdoc.trailing().as_str().unwrap_or("").to_string();
            gdoc.set_trailing("");
        }
        let root = gdoc.as_table_mut();
        let keys: Vec<String> = root.iter().map(|(k, _)| k.to_string()).collect();
        for k in keys {
            let is_section = ObjectKind::ALL.iter().any(|kd| kd.section() == k);
            if is_section {
                // Its Objects go to the pool, tagged with this Group.
                if let Some(sect) = root.get_mut(&k).and_then(Item::as_table_mut) {
                    let sec = ObjectKind::ALL
                        .iter()
                        .find(|kd| kd.section() == k)
                        .map(|kd| kd.section())
                        .expect("matched above");
                    let ids: Vec<String> = sect.iter().map(|(i, _)| i.to_string()).collect();
                    for oid in ids {
                        if let Some((key, mut item)) = sect.remove_entry(&oid) {
                            tag_group(&mut item, id);
                            pool.insert((sec, oid), (key, item));
                        }
                    }
                }
            } else if let Some((key, item)) = root.remove_entry(&k) {
                gt.insert_formatted(&key, item);
            }
        }
        gt.decor_mut().set_prefix(ensure_blank_before(&prefix));
        let my = *next;
        *next += 1;
        renumber_children(&mut gt, next);
        gt.set_position(my);
        if let Some(sub) = build_groups(dir, &g.groups, &path, pool, next, report, removed_dirs)? {
            gt.insert("groups", Item::Table(sub));
        }
        out.insert(id, Item::Table(gt));

        io(fs::remove_file(&file), &format!("remove {rel}"))?;
        report.removed.push(rel);
        removed_dirs.push(gdir);
    }
    Ok(Some(out))
}

/// Renumber the nested tables of a header-less-position-free table: the
/// table itself keeps a position assigned by the caller afterwards.
fn renumber_children(t: &mut Table, next: &mut usize) {
    let mut olds = Vec::new();
    collect_positions(t, &mut olds);
    olds.sort_unstable();
    olds.dedup();
    let base = *next;
    *next += olds.len();
    apply_positions(t, &olds, base);
}

/// Add `group = "<id>"` as the first key of an Object's table.
fn tag_group(item: &mut Item, gid: &str) {
    match item {
        Item::Table(t) => {
            t.insert("group", toml_edit::value(gid));
            t.sort_values_by(|a, _, b, _| (b.get() == "group").cmp(&(a.get() == "group")));
        }
        other => {
            if let Some(t) = other.as_table_like_mut() {
                t.insert("group", toml_edit::value(gid));
            }
        }
    }
}

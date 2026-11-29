//! Incremental updates: after a command (or an undo or redo) only the
//! Objects in the edited chunks are read again, the in-memory [`Index`] is
//! patched, and only the Objects that can be affected are validated again:
//! the edited ones plus whatever refers to an Object that changed.
//!
//! The result is the same Project and the same Diagnostics, in the same
//! order, that opening the new files from scratch gives; that is what the
//! differential tests check. Whenever a shortcut does not apply (a file was
//! created or removed, the files do not read cleanly, the Project has
//! Diagnostics from loading split storage), [`Session::install_patch`] falls
//! back to reading everything again.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use indexmap::IndexMap;
use toml_edit::ImDocument;

use super::super::chunks::{ChunkMeta, Chunking, FileChunks};
use super::{error_keys, open_texts, warning_keys, Patch, Rejected, Session};
use crate::diagnostic::{Diagnostic, Severity};
use crate::index::Index;
use crate::model::{Group, Manifest, ObjectKind};
use crate::project::Project;
use crate::split::{parse_group_file, read_order_item, GroupAttrs, GROUP_FILE, ORDER_KEY};
use crate::validate::{has_kind, Locate, Owner};

/// Diagnostics by the check that produced them.
#[derive(Default)]
pub(super) struct Store {
    by_owner: HashMap<Owner, Vec<Diagnostic>>,
}

impl Store {
    pub fn from_tagged(tagged: Vec<(Owner, Diagnostic)>) -> Store {
        let mut s = Store::default();
        for (o, d) in tagged {
            s.by_owner.entry(o).or_default().push(d);
        }
        s
    }

    /// Every Diagnostic, in the order a full validation reports them.
    pub fn flat(&self, m: &Manifest) -> Vec<Diagnostic> {
        let mut owners: Vec<(&Owner, (u8, u8, usize))> =
            self.by_owner.keys().map(|o| (o, o.order_key(m))).collect();
        owners.sort_by_key(|(_, k)| *k);
        owners
            .into_iter()
            .flat_map(|(o, _)| self.by_owner[o].iter().cloned())
            .collect()
    }
}

type Key = (String, String, Option<String>);

fn key(d: &Diagnostic) -> Key {
    (d.code.to_string(), d.message.clone(), d.id_path.clone())
}

fn newlines(s: &str) -> usize {
    s.bytes().filter(|&b| b == b'\n').count()
}

/// A Group's path of directory names and, when the edited chunk holds them,
/// its attributes (and whether its unknown keys are among them).
type GroupFileEdit = (Vec<String>, Option<(GroupAttrs, bool)>);

type Side = (Vec<(ObjectKind, String)>, Vec<String>);

type ParsedChunks = HashMap<(String, usize), Option<(ImDocument<String>, usize)>>;

/// One edited chunk, read again.
struct Edited {
    file: String,
    chunk: usize,
    /// The patch replaces the whole file, not one chunk.
    whole: bool,
    /// The file was created or removed.
    appears_or_goes: bool,
    old_objs: Vec<(ObjectKind, String)>,
    old_tops: Vec<String>,
    new_tops: Vec<String>,
    /// The chunk's new content: Objects and, in the manifest, root keys.
    frag: Manifest,
    /// For a `group.toml`: the Group's path of directory names and, when
    /// this chunk holds them, its attributes (and whether the unknown keys
    /// are among them).
    group_file: Option<GroupFileEdit>,
    is_manifest: bool,
}

macro_rules! sections {
    ($mac:ident) => {
        $mac!(ObjectKind::Table, tables);
        $mac!(ObjectKind::View, views);
        $mac!(ObjectKind::Procedure, procedures);
        $mac!(ObjectKind::Trigger, triggers);
        $mac!(ObjectKind::Sequence, sequences);
        $mac!(ObjectKind::Enum, enums);
    };
}

fn ids_of(m: &Manifest, kind: ObjectKind) -> Vec<(ObjectKind, String)> {
    m.ids(kind)
        .into_iter()
        .map(|i| (kind, i.to_string()))
        .collect()
}

fn is_head_key(k: &str) -> bool {
    super::super::chunks::section_kind(k).is_none()
}

/// Where a Diagnostic of one owner is located: the chunk of the file that
/// holds what the TOML path addresses.
struct Env<'a> {
    texts: &'a BTreeMap<String, String>,
    chunking: &'a Chunking,
    m: &'a Manifest,
    manifest_file: &'a str,
    split: bool,
    parsed: RefCell<ParsedChunks>,
}

impl Env<'_> {
    /// The file and chunk holding Object `kind`/`id`.
    fn object_chunk(&self, kind: ObjectKind, id: &str) -> Option<(String, usize)> {
        let file = if self.split {
            let group = match kind {
                ObjectKind::Table => self.m.tables.get(id).map(|o| o.group.clone()),
                ObjectKind::View => self.m.views.get(id).map(|o| o.group.clone()),
                ObjectKind::Procedure => self.m.procedures.get(id).map(|o| o.group.clone()),
                ObjectKind::Trigger => self.m.triggers.get(id).map(|o| o.group.clone()),
                ObjectKind::Sequence => self.m.sequences.get(id).map(|o| o.group.clone()),
                ObjectKind::Enum => self.m.enums.get(id).map(|o| o.group.clone()),
            }?;
            match group {
                None => self.manifest_file.to_string(),
                Some(g) => format!(
                    "{}/{GROUP_FILE}",
                    super::group_path(&self.m.groups, &g, "")?
                ),
            }
        } else {
            self.manifest_file.to_string()
        };
        let fc = self.chunking.get(&file)?;
        let section = kind.section();
        let chunk = (0..fc.count())
            .find(|&i| {
                fc.meta[i]
                    .as_ref()
                    .is_some_and(|m| m.has_object(section, id))
            })
            .unwrap_or(0);
        Some((file, chunk))
    }

    /// The file, chunk and path inside the chunk for a head path.
    fn head_target<'p>(&self, path: &'p [&'p str]) -> Option<(String, usize, Vec<&'p str>)> {
        if self.split && path.first() == Some(&"groups") {
            // the Group's own file; the path below it is relative to that file
            let mut chain: Vec<String> = Vec::new();
            let mut i = 1;
            while i < path.len() {
                chain.push(path[i].to_string());
                i += 1;
                if i + 1 < path.len() && path[i] == "groups" {
                    i += 1;
                } else {
                    break;
                }
            }
            return Some((
                format!("{}/{GROUP_FILE}", chain.join("/")),
                0,
                path[i..].to_vec(),
            ));
        }
        let file = self.manifest_file.to_string();
        let fc = self.chunking.get(&file)?;
        let chunk = path
            .first()
            .and_then(|k| {
                (0..fc.count()).find(|&i| {
                    fc.meta[i]
                        .as_ref()
                        .is_some_and(|m| m.tops.iter().any(|t| t == k))
                })
            })
            .unwrap_or(0);
        Some((file, chunk, path.to_vec()))
    }

    /// Line of the deepest existing item along `path` in a chunk (as
    /// `Locator` does for a whole file), counted from the file's first line.
    fn line(&self, file: &str, chunk: usize, path: &[&str]) -> Option<u32> {
        let mut parsed = self.parsed.borrow_mut();
        let entry = parsed
            .entry((file.to_string(), chunk))
            .or_insert_with(|| {
                let text = self.texts.get(file)?;
                let fc = self.chunking.get(file)?;
                let range = fc.range(chunk);
                let base = 1 + newlines(&text[..range.start]);
                let doc = ImDocument::parse(text[range].to_string()).ok()?;
                Some((doc, base))
            })
            .as_ref()?;
        let (doc, base) = (&entry.0, entry.1);
        let src: &str = doc.raw();
        let mut item = doc.as_item();
        let mut span = item.span();
        for seg in path {
            match item.get(seg) {
                Some(next) => {
                    item = next;
                    if let Some(s) = item.span() {
                        span = Some(s);
                    }
                }
                None => break,
            }
        }
        span.map(|s| {
            let end = s.start.min(src.len());
            (base + newlines(&src[..end])) as u32
        })
    }
}

struct OwnerLoc<'a> {
    env: &'a Env<'a>,
    owner: &'a Owner,
}

impl Locate for OwnerLoc<'_> {
    fn diag(
        &self,
        severity: Severity,
        code: &'static str,
        message: String,
        toml_path: &[&str],
        id_path: Option<String>,
    ) -> Diagnostic {
        let target = match self.owner {
            Owner::IdUnique(k, id) | Owner::GroupClash(k, id) | Owner::Object(k, id) => self
                .env
                .object_chunk(*k, id)
                .map(|(f, c)| (f, c, toml_path.to_vec())),
            Owner::Root | Owner::Groups | Owner::Loader => self.env.head_target(toml_path),
        };
        let (file, line) = match target {
            Some((f, c, p)) => {
                let line = self.env.line(&f, c, &p);
                (Some(f), line)
            }
            None => (None, None),
        };
        Diagnostic {
            severity,
            code,
            message,
            file,
            line,
            id_path,
        }
    }
}

impl Session {
    /// Make `next` (the files after `patch`) the Project: the model, the
    /// index and the Diagnostics. Returns the warnings the change
    /// introduced. With `enforce`, a change that introduces an error is
    /// refused and the Session is left as it was (the caller has not yet
    /// replaced the files).
    pub(super) fn install_patch(
        &mut self,
        patch: &Patch,
        next: &BTreeMap<String, String>,
        next_chunking: &Chunking,
        enforce: bool,
    ) -> Result<Vec<Diagnostic>, Rejected> {
        let result = self.install_files(patch, next, next_chunking, enforce);
        if result.is_ok() {
            for f in &patch.files {
                self.layout_index
                    .update_file(&f.path, next.get(&f.path).map(String::as_str));
            }
        }
        result
    }

    fn install_files(
        &mut self,
        patch: &Patch,
        next: &BTreeMap<String, String>,
        next_chunking: &Chunking,
        enforce: bool,
    ) -> Result<Vec<Diagnostic>, Rejected> {
        if let Some(result) = self.try_incremental(patch, next, next_chunking, enforce) {
            return result;
        }
        let (opened, tagged) = open_texts(next, &self.manifest_file);
        let before = error_keys(&self.diagnostics);
        let mut introduced: Vec<Diagnostic> = Vec::new();
        let mut seen: BTreeMap<_, usize> = BTreeMap::new();
        for d in opened.diagnostics.iter().filter(|d| d.is_error()) {
            let k = key(d);
            let n = seen.entry(k.clone()).or_insert(0);
            *n += 1;
            if *n > before.get(&k).copied().unwrap_or(0) {
                introduced.push(d.clone());
            }
        }
        let Some(project) = opened.project else {
            return Err(Rejected {
                diagnostics: opened.diagnostics,
            });
        };
        if enforce && !introduced.is_empty() {
            return Err(Rejected {
                diagnostics: introduced,
            });
        }
        let old_warnings = warning_keys(&self.diagnostics);
        let warnings = opened
            .diagnostics
            .iter()
            .filter(|d| !d.is_error() && !old_warnings.contains(&key(d)))
            .cloned()
            .collect();
        self.install(project, tagged, opened.diagnostics, next);
        Ok(warnings)
    }

    /// Replace the model, index and Diagnostics with a freshly opened Project.
    pub(super) fn install(
        &mut self,
        project: Project,
        tagged: Vec<(Owner, Diagnostic)>,
        diagnostics: Vec<Diagnostic>,
        files: &BTreeMap<String, String>,
    ) {
        self.read_split = files.keys().any(|k| k.ends_with(GROUP_FILE));
        self.fast_ok = !tagged.iter().any(|(o, _)| *o == Owner::Loader);
        self.store = Store::from_tagged(tagged);
        self.index = Index::build(&project.manifest);
        self.project = project;
        self.diagnostics = diagnostics;
    }

    /// Put the Project back as `self.texts` has it (after a refused change
    /// that had already patched the model).
    fn rebuild(&mut self) {
        let (opened, tagged) = open_texts(&self.texts, &self.manifest_file);
        if let Some(project) = opened.project {
            let files = self.texts.clone();
            self.install(project, tagged, opened.diagnostics, &files);
        }
    }

    fn try_incremental(
        &mut self,
        patch: &Patch,
        next: &BTreeMap<String, String>,
        next_chunking: &Chunking,
        enforce: bool,
    ) -> Option<Result<Vec<Diagnostic>, Rejected>> {
        // ---- read the edited chunks again; nothing is changed until all work
        let mut edited: Vec<Edited> = Vec::new();
        for f in &patch.files {
            let is_manifest = f.path == self.manifest_file;
            let is_group = f.path.ends_with(GROUP_FILE) && f.path != self.manifest_file;
            if !is_manifest && !is_group {
                continue; // a Layout: not part of the model
            }
            if !self.fast_ok {
                return None;
            }
            // Only a Group's file can come and go (split storage).
            let appears_or_goes = f.before.is_none() || f.after.is_none();
            if appears_or_goes && (is_manifest || !self.read_split) {
                return None;
            }
            let whole = f.chunk.is_none();
            let chunk = f.chunk.unwrap_or(0);
            let old_fc = self.chunking.get(&f.path);
            let new_fc = next_chunking.get(&f.path);
            // what the file held before and holds now (a whole-file patch
            // covers every chunk; a missing file holds nothing)
            let side = |fc: Option<&FileChunks>, exists: bool| -> Option<Side> {
                if !exists {
                    return Some((Vec::new(), Vec::new()));
                }
                let fc = fc?;
                let metas: Vec<&ChunkMeta> = if whole {
                    fc.meta.iter().map(|m| m.as_ref()).collect::<Option<_>>()?
                } else {
                    vec![fc.meta.get(chunk)?.as_ref()?]
                };
                Some((
                    metas.iter().flat_map(|m| m.objs.iter().cloned()).collect(),
                    metas.iter().flat_map(|m| m.tops.iter().cloned()).collect(),
                ))
            };
            let (old_objs, old_tops) = side(old_fc, f.before.is_some())?;
            let (_, new_tops) = side(new_fc, f.after.is_some())?;
            let text: Option<&str> = match (&f.after, new_fc) {
                (Some(_), Some(fc)) => {
                    let all = next.get(&f.path)?;
                    Some(if whole { all } else { &all[fc.range(chunk)] })
                }
                _ => None,
            };
            let (frag, group_file) = if is_manifest {
                let text = text?;
                let src = if new_tops.iter().any(|t| t == "format_version") {
                    text.to_string()
                } else {
                    format!("format_version = 1\n{text}")
                };
                (toml_edit::de::from_str::<Manifest>(&src).ok()?, None)
            } else {
                let chain: Vec<String> = f
                    .path
                    .strip_suffix(&format!("/{GROUP_FILE}"))?
                    .split('/')
                    .map(String::from)
                    .collect();
                match text {
                    None => (empty_manifest(), Some((chain, None))), // removed
                    Some(text) => {
                        let (own, attrs) = parse_group_file(text).ok()?;
                        // Group attributes are root keys: only the first chunk
                        // has them (unknown keys elsewhere make this a job for
                        // a full read)
                        let known = ["display_name", "comment", "color"];
                        let others = old_tops
                            .iter()
                            .chain(&new_tops)
                            .any(|t| is_head_key(t) && !known.contains(&t.as_str()));
                        let chunked = new_fc.is_some_and(|fc| fc.count() > 1);
                        if !whole && chunked && others {
                            return None;
                        }
                        let attrs = (whole || chunk == 0).then_some((attrs, whole || !chunked));
                        (own, Some((chain, attrs)))
                    }
                }
            };
            let mut e = Edited {
                file: f.path.clone(),
                chunk,
                whole,
                appears_or_goes,
                old_objs,
                old_tops,
                new_tops,
                frag,
                group_file,
                is_manifest,
            };
            // a `group` key must agree with where the Object is stored
            let gid: Option<String> = match &e.group_file {
                Some((chain, _)) => chain.last().cloned(),
                None => None,
            };
            if self.read_split {
                macro_rules! check {
                    ($kind:expr, $f:ident) => {
                        for obj in e.frag.$f.values_mut() {
                            if obj.group.is_some() && obj.group != gid {
                                return None;
                            }
                            obj.group = gid.clone();
                        }
                    };
                }
                sections!(check);
                if !e.frag.groups.is_empty() {
                    return None;
                }
            }
            edited.push(e);
        }
        if edited.is_empty() {
            return Some(Ok(Vec::new()));
        }
        // The Project is read as split storage only while some Group has a
        // directory; without one it is read as a single file.
        if next.keys().any(|k| k.ends_with(GROUP_FILE)) != self.read_split {
            return None;
        }

        // Ids must stay unique: a new Id may not already be defined somewhere
        // this patch does not touch.
        let mut all_old: HashSet<(ObjectKind, String)> = HashSet::new();
        for e in &edited {
            all_old.extend(e.old_objs.iter().cloned());
        }
        let mut new_ids: Vec<Vec<(ObjectKind, String)>> = Vec::new();
        let mut seen_new: HashSet<(ObjectKind, String)> = HashSet::new();
        for e in &edited {
            let mut ids = Vec::new();
            for kind in ObjectKind::ALL {
                ids.extend(ids_of(&e.frag, kind));
            }
            for o in &ids {
                if !seen_new.insert(o.clone()) {
                    return None;
                }
                if !all_old.contains(o) && has_kind(&self.project.manifest, o.0, &o.1) {
                    return None;
                }
            }
            new_ids.push(ids);
        }
        // a split Group's attributes are updated in place, so it must exist
        for e in edited.iter().filter(|e| !e.appears_or_goes) {
            if let Some((chain, _)) = &e.group_file {
                let mut g = &self.project.manifest.groups;
                let mut node: Option<&Group> = None;
                for c in chain {
                    node = g.get(c);
                    g = &node?.groups;
                }
                node?;
            }
        }
        // the manifest's `[order]` (split) decides the merge order below
        let order_hints = if self.read_split {
            let fc = next_chunking.get(&self.manifest_file)?;
            let idx = (0..fc.count()).find(|&i| {
                fc.meta[i]
                    .as_ref()
                    .is_some_and(|m| m.tops.iter().any(|t| t == ORDER_KEY))
            });
            Some(match idx {
                Some(i) => {
                    let text = &next.get(&self.manifest_file)?[fc.range(i)];
                    let doc = ImDocument::parse(text.to_string()).ok()?;
                    read_order_item(doc.get(ORDER_KEY))
                }
                None => Default::default(),
            })
        } else {
            None
        };

        // Groups that came or went change the tree; it is rebuilt from the
        // files, keeping the attributes of Groups whose file was not read.
        let new_tree = if edited.iter().any(|e| e.appears_or_goes) {
            let hints = order_hints.as_ref().map_or(&[][..], |h| &h.groups[..]);
            Some(build_tree(
                &self.project.manifest.groups,
                next,
                &edited,
                hints,
            )?)
        } else {
            None
        };

        // ---- from here on the model changes
        let touched: BTreeSet<(ObjectKind, String)> = all_old
            .iter()
            .cloned()
            .chain(new_ids.iter().flatten().cloned())
            .collect();
        let mut dirty: BTreeSet<(ObjectKind, String)> = BTreeSet::new();
        for (_, id) in &touched {
            for r in self.index.inbound(id) {
                dirty.insert((r.owner_kind, r.owner.clone()));
            }
        }
        let old_group_ids = self.index.groups().clone();
        let mut structural: BTreeSet<ObjectKind> = BTreeSet::new();
        let mut head_touched = false;
        let mut order_touched = false;

        // removals first (an Object may move between chunks)
        for (e, ids) in edited.iter().zip(&new_ids) {
            let keep: HashSet<&(ObjectKind, String)> = ids.iter().collect();
            for o in &e.old_objs {
                if !keep.contains(o) {
                    let m = &mut self.project.manifest;
                    if has_kind(m, o.0, &o.1) {
                        self.index.remove(m, o.0, &o.1);
                        match o.0 {
                            ObjectKind::Table => m.tables.shift_remove(&o.1).is_some(),
                            ObjectKind::View => m.views.shift_remove(&o.1).is_some(),
                            ObjectKind::Procedure => m.procedures.shift_remove(&o.1).is_some(),
                            ObjectKind::Trigger => m.triggers.shift_remove(&o.1).is_some(),
                            ObjectKind::Sequence => m.sequences.shift_remove(&o.1).is_some(),
                            ObjectKind::Enum => m.enums.shift_remove(&o.1).is_some(),
                        };
                        structural.insert(o.0);
                    }
                }
            }
        }
        for e in &mut edited {
            let mut frag = std::mem::replace(&mut e.frag, empty_manifest());
            macro_rules! upsert {
                ($kind:expr, $f:ident) => {
                    for (id, obj) in std::mem::take(&mut frag.$f) {
                        let m = &mut self.project.manifest;
                        if m.$f.contains_key(&id) {
                            self.index.remove(m, $kind, &id);
                            m.$f.insert(id.clone(), obj);
                        } else {
                            m.$f.insert(id.clone(), obj);
                            structural.insert($kind);
                        }
                        self.index.add(&self.project.manifest, $kind, &id);
                    }
                };
            }
            sections!(upsert);
            // root keys of the manifest and the attributes of a Group
            let head_keys: BTreeSet<&String> = e
                .old_tops
                .iter()
                .chain(&e.new_tops)
                .filter(|k| is_head_key(k))
                .collect();
            if e.is_manifest && !head_keys.is_empty() {
                head_touched = true;
                apply_head(
                    &mut self.project.manifest,
                    frag,
                    &head_keys,
                    self.read_split,
                );
            }
            if e.is_manifest && e.new_tops.iter().chain(&e.old_tops).any(|t| t == ORDER_KEY) {
                order_touched = true;
            }
            if let Some((chain, Some((attrs, with_extra)))) = e.group_file.take() {
                head_touched = true;
                if new_tree.is_none() {
                    set_group_attrs(&mut self.project.manifest.groups, &chain, attrs, with_extra);
                }
            }
        }
        if let Some(tree) = new_tree {
            head_touched = true;
            self.project.manifest.groups = tree;
        }
        self.index.set_groups(&self.project.manifest);
        let new_group_ids = self.index.groups().clone();
        let changed_gids: BTreeSet<String> = old_group_ids
            .symmetric_difference(&new_group_ids)
            .cloned()
            .collect();

        // objects come back in the order a full open gives them
        let reorder: Vec<ObjectKind> = ObjectKind::ALL
            .into_iter()
            .filter(|k| structural.contains(k) || (self.read_split && order_touched))
            .collect();
        if !reorder.is_empty() {
            self.reorder(&reorder, next, next_chunking, order_hints.as_ref());
        }

        // ---- who has to be checked again
        let m = &self.project.manifest;
        let mut owners: BTreeSet<OwnerOrd> = BTreeSet::new();
        let mut dropped: Vec<Owner> = Vec::new();
        for (_, id) in &touched {
            for r in self.index.inbound(id) {
                dirty.insert((r.owner_kind, r.owner.clone()));
            }
        }
        for o in &touched {
            if has_kind(m, o.0, &o.1) {
                dirty.insert(o.clone());
            } else {
                dropped.push(Owner::Object(o.0, o.1.clone()));
                dropped.push(Owner::IdUnique(o.0, o.1.clone()));
                dropped.push(Owner::GroupClash(o.0, o.1.clone()));
            }
        }
        for g in &changed_gids {
            for o in self.index.members(g) {
                dirty.insert(o.clone());
            }
        }
        let mut id_checks: BTreeSet<String> = touched.iter().map(|(_, id)| id.clone()).collect();
        id_checks.extend(changed_gids.iter().cloned());
        for id in &id_checks {
            for kind in ObjectKind::ALL {
                if has_kind(m, kind, id) {
                    owners.insert(OwnerOrd(Owner::IdUnique(kind, id.clone())));
                    owners.insert(OwnerOrd(Owner::GroupClash(kind, id.clone())));
                }
            }
        }
        for (kind, id) in &dirty {
            if has_kind(m, *kind, id) {
                owners.insert(OwnerOrd(Owner::Object(*kind, id.clone())));
            }
        }
        if head_touched || !changed_gids.is_empty() {
            owners.insert(OwnerOrd(Owner::Root));
            owners.insert(OwnerOrd(Owner::Groups));
        }

        // ---- check them against the new files
        let env = Env {
            texts: next,
            chunking: next_chunking,
            m,
            manifest_file: &self.manifest_file,
            split: self.read_split,
            parsed: RefCell::new(HashMap::new()),
        };
        let group_ids = self.index.groups();
        let mut fresh: Vec<(Owner, Vec<Diagnostic>)> = Vec::new();
        for OwnerOrd(o) in &owners {
            let loc = OwnerLoc {
                env: &env,
                owner: o,
            };
            fresh.push((o.clone(), o.validate(m, &loc, group_ids)));
        }
        fresh.sort_by_key(|(o, _)| o.order_key(m));

        let mut introduced: Vec<Diagnostic> = Vec::new();
        let mut new_warnings: Vec<Diagnostic> = Vec::new();
        for (o, ds) in &fresh {
            let old = self.store.by_owner.get(o);
            let mut old_err: HashMap<Key, usize> = HashMap::new();
            let mut old_warn: HashSet<Key> = HashSet::new();
            for d in old.into_iter().flatten() {
                if d.is_error() {
                    *old_err.entry(key(d)).or_insert(0) += 1;
                } else {
                    old_warn.insert(key(d));
                }
            }
            let mut seen: HashMap<Key, usize> = HashMap::new();
            for d in ds {
                if d.is_error() {
                    let n = seen.entry(key(d)).or_insert(0);
                    *n += 1;
                    if *n > old_err.get(&key(d)).copied().unwrap_or(0) {
                        introduced.push(d.clone());
                    }
                } else if !old_warn.contains(&key(d)) {
                    new_warnings.push(d.clone());
                }
            }
        }
        if enforce && !introduced.is_empty() {
            self.rebuild();
            return Some(Err(Rejected {
                diagnostics: introduced,
            }));
        }

        // ---- keep the result
        let mut shifts: Vec<(String, usize, isize)> = Vec::new();
        for e in edited.iter().filter(|e| !e.whole) {
            let old_fc = &self.chunking[&e.file];
            let old_text = &self.texts[&e.file];
            let range = old_fc.range(e.chunk);
            let base = 1 + newlines(&old_text[..range.start]);
            let old_nl = newlines(&old_text[range.clone()]);
            let new_fc = &next_chunking[&e.file];
            let new_nl = newlines(&next[&e.file][new_fc.range(e.chunk)]);
            if new_nl != old_nl {
                shifts.push((
                    e.file.clone(),
                    base + old_nl,
                    new_nl as isize - old_nl as isize,
                ));
            }
        }
        for o in dropped {
            self.store.by_owner.remove(&o);
        }
        for (o, _) in &fresh {
            self.store.by_owner.remove(o);
        }
        if !shifts.is_empty() {
            for d in self.store.by_owner.values_mut().flatten() {
                let (Some(file), Some(line)) = (&d.file, d.line) else {
                    continue;
                };
                let delta: isize = shifts
                    .iter()
                    .filter(|(f, at, _)| f == file && line as usize >= *at)
                    .map(|(_, _, delta)| delta)
                    .sum();
                if delta != 0 {
                    d.line = Some((line as isize + delta) as u32);
                }
            }
        }
        for (o, ds) in fresh {
            if !ds.is_empty() {
                self.store.by_owner.insert(o, ds);
            }
        }
        self.diagnostics = self.store.flat(&self.project.manifest);
        Some(Ok(new_warnings))
    }

    /// Put the Objects of `kinds` in the order a full open gives them.
    fn reorder(
        &mut self,
        kinds: &[ObjectKind],
        next: &BTreeMap<String, String>,
        chunking: &Chunking,
        hints: Option<&crate::split::Order>,
    ) {
        // files in merge order: the manifest, then each Group's file
        let files: Vec<String> = if self.read_split {
            merge_files(
                next,
                &self.manifest_file,
                hints.map_or(&[][..], |h| &h.groups),
            )
        } else {
            vec![self.manifest_file.clone()]
        };
        for &kind in kinds {
            let mut target: Vec<&str> = Vec::new();
            for f in &files {
                let Some(fc) = chunking.get(f) else { continue };
                for meta in fc.meta.iter().flatten() {
                    target.extend(
                        meta.objs
                            .iter()
                            .filter(|(k, _)| *k == kind)
                            .map(|(_, id)| id.as_str()),
                    );
                }
            }
            let mut pos: HashMap<&str, usize> =
                target.iter().enumerate().map(|(i, id)| (*id, i)).collect();
            if let Some(ids) = hints
                .and_then(|h| h.sections.get(kind.section()))
                .filter(|v| !v.is_empty())
            {
                // `[order]` hints: stable sort by position in the hint list
                let hint: HashMap<&str, usize> = ids
                    .iter()
                    .enumerate()
                    .map(|(i, id)| (id.as_str(), i))
                    .collect();
                let mut sorted = target.clone();
                sorted.sort_by_key(|id| hint.get(id).copied().unwrap_or(usize::MAX));
                pos = sorted.iter().enumerate().map(|(i, id)| (*id, i)).collect();
            }
            let m = &mut self.project.manifest;
            macro_rules! sort {
                ($map:expr) => {{
                    let in_order = {
                        let mut last = 0;
                        $map.keys().all(|k| match pos.get(k.as_str()) {
                            Some(&p) => {
                                let ok = p >= last;
                                last = p;
                                ok
                            }
                            None => true,
                        })
                    };
                    if !in_order {
                        $map.sort_by(|a, _, b, _| {
                            let p = |k: &String| pos.get(k.as_str()).copied().unwrap_or(usize::MAX);
                            p(a).cmp(&p(b))
                        });
                    }
                }};
            }
            match kind {
                ObjectKind::Table => sort!(m.tables),
                ObjectKind::View => sort!(m.views),
                ObjectKind::Procedure => sort!(m.procedures),
                ObjectKind::Trigger => sort!(m.triggers),
                ObjectKind::Sequence => sort!(m.sequences),
                ObjectKind::Enum => sort!(m.enums),
            }
        }
    }
}

/// An owner with a total order, for a deterministic set.
#[derive(PartialEq, Eq)]
struct OwnerOrd(Owner);

impl Ord for OwnerOrd {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        format!("{:?}", self.0).cmp(&format!("{:?}", other.0))
    }
}

impl PartialOrd for OwnerOrd {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

fn empty_manifest() -> Manifest {
    Manifest {
        format_version: 0,
        generator: None,
        name: None,
        dialects: Vec::new(),
        default_layout: None,
        groups: IndexMap::new(),
        tables: IndexMap::new(),
        views: IndexMap::new(),
        procedures: IndexMap::new(),
        triggers: IndexMap::new(),
        sequences: IndexMap::new(),
        enums: IndexMap::new(),
        targets: Default::default(),
        sources: IndexMap::new(),
        extra: IndexMap::new(),
    }
}

/// The Group at `path` (directory names from the root) in a tree.
fn find_group<'a>(tree: &'a IndexMap<String, Group>, path: &[String]) -> Option<&'a Group> {
    let (first, rest) = path.split_first()?;
    let node = tree.get(first)?;
    if rest.is_empty() {
        Some(node)
    } else {
        find_group(&node.groups, rest)
    }
}

/// The Group tree for the files in `next`: directory names alphabetical
/// unless `[order] groups` says otherwise. Attributes come from the files
/// read in this change, else from the existing tree.
fn build_tree(
    old: &IndexMap<String, Group>,
    next: &BTreeMap<String, String>,
    edited: &[Edited],
    order_groups: &[String],
) -> Option<IndexMap<String, Group>> {
    let mut children: BTreeMap<Vec<String>, Vec<String>> = BTreeMap::new();
    for path in next.keys() {
        let Some(dir) = path.strip_suffix(&format!("/{GROUP_FILE}")) else {
            continue;
        };
        let mut segs: Vec<String> = dir.split('/').map(String::from).collect();
        let name = segs.pop()?;
        if segs.contains(&name) {
            return None; // a Group inside itself: reported when loading
        }
        children.entry(segs).or_default().push(name);
    }
    fn walk(
        parent: &[String],
        children: &BTreeMap<Vec<String>, Vec<String>>,
        old: &IndexMap<String, Group>,
        edited: &[Edited],
        order_groups: &[String],
    ) -> Option<IndexMap<String, Group>> {
        let mut names = children.get(parent).cloned().unwrap_or_default();
        names.sort();
        names.sort_by_key(|n| {
            let mut path = parent.to_vec();
            path.push(n.clone());
            order_groups
                .iter()
                .position(|g| *g == path.join("/"))
                .unwrap_or(usize::MAX)
        });
        let mut out = IndexMap::new();
        for name in names {
            let mut path = parent.to_vec();
            path.push(name.clone());
            let read = edited.iter().find_map(|e| match &e.group_file {
                Some((chain, Some((attrs, with_extra)))) if *chain == path => {
                    Some((attrs, *with_extra))
                }
                _ => None,
            });
            let existing = find_group(old, &path);
            let (display_name, comment, color, extra) = match (read, existing) {
                (Some((a, true)), _) => (
                    a.display_name.clone(),
                    a.comment.clone(),
                    a.color.clone(),
                    a.extra.clone(),
                ),
                (Some((a, false)), Some(o)) => (
                    a.display_name.clone(),
                    a.comment.clone(),
                    a.color.clone(),
                    o.extra.clone(),
                ),
                (None, Some(o)) => (
                    o.display_name.clone(),
                    o.comment.clone(),
                    o.color.clone(),
                    o.extra.clone(),
                ),
                _ => return None,
            };
            out.insert(
                name,
                Group {
                    display_name,
                    comment,
                    color,
                    groups: walk(&path, children, old, edited, order_groups)?,
                    extra,
                },
            );
        }
        Some(out)
    }
    walk(&[], &children, old, edited, order_groups)
}

/// Files in the order the loader merges them: the manifest, then Groups
/// depth first (directory names alphabetical unless `[order] groups` says
/// otherwise).
fn merge_files(
    texts: &BTreeMap<String, String>,
    manifest_file: &str,
    order_groups: &[String],
) -> Vec<String> {
    let mut children: BTreeMap<Vec<String>, Vec<String>> = BTreeMap::new();
    for path in texts.keys() {
        let Some(dir) = path.strip_suffix(&format!("/{GROUP_FILE}")) else {
            continue;
        };
        let mut segs: Vec<String> = dir.split('/').map(String::from).collect();
        let name = segs.pop().expect("non-empty");
        children.entry(segs).or_default().push(name);
    }
    // the manifest's own Objects come first
    let mut out = vec![manifest_file.to_string()];
    fn walk(
        parent: &[String],
        children: &BTreeMap<Vec<String>, Vec<String>>,
        order_groups: &[String],
        out: &mut Vec<String>,
    ) {
        let Some(names) = children.get(parent) else {
            return;
        };
        let mut names = names.clone();
        names.sort();
        names.sort_by_key(|n| {
            let mut path = parent.to_vec();
            path.push(n.clone());
            order_groups
                .iter()
                .position(|g| *g == path.join("/"))
                .unwrap_or(usize::MAX)
        });
        for name in names {
            if parent.contains(&name) {
                continue;
            }
            let mut path = parent.to_vec();
            path.push(name);
            out.push(format!("{}/{GROUP_FILE}", path.join("/")));
            walk(&path, children, order_groups, out);
        }
    }
    walk(&[], &children, order_groups, &mut out);
    out
}

/// Apply a manifest chunk's root keys: what `keys` names comes from `frag`.
fn apply_head(m: &mut Manifest, mut frag: Manifest, keys: &BTreeSet<&String>, split: bool) {
    for k in keys {
        match k.as_str() {
            "format_version" => m.format_version = frag.format_version,
            "generator" => m.generator = frag.generator.take(),
            "name" => m.name = frag.name.take(),
            "default_layout" => m.default_layout = frag.default_layout.take(),
            "dialects" => m.dialects = std::mem::take(&mut frag.dialects),
            "targets" => m.targets = std::mem::take(&mut frag.targets),
            "sources" => m.sources = std::mem::take(&mut frag.sources),
            "groups" => {
                if !split {
                    m.groups = std::mem::take(&mut frag.groups);
                }
            }
            other => {
                // the loader hides `[order]` from the model in split storage
                if split && other == ORDER_KEY {
                    continue;
                }
                m.extra.shift_remove(other);
                if let Some(v) = frag.extra.shift_remove(other) {
                    m.extra.insert(other.to_string(), v);
                }
            }
        }
    }
}

fn set_group_attrs(
    groups: &mut IndexMap<String, Group>,
    chain: &[String],
    attrs: GroupAttrs,
    with_extra: bool,
) {
    let mut g = groups;
    for (i, c) in chain.iter().enumerate() {
        let Some(node) = g.get_mut(c) else { return };
        if i + 1 == chain.len() {
            node.display_name = attrs.display_name;
            node.comment = attrs.comment;
            node.color = attrs.color;
            if with_extra {
                node.extra = attrs.extra;
            }
            return;
        }
        g = &mut node.groups;
    }
}

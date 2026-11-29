//! Split storage: one directory per Group, named after its Id, nested Groups
//! as subdirectories. A directory is a Group when it holds `group.toml`; the
//! file's location is the Objects' membership. Opening merges every file into
//! the same [`Manifest`] a single-file Project produces.
//!
//! Merged order is: the manifest's own Objects, then each Group depth-first,
//! Groups alphabetical by directory name. An optional `[order]` table in the
//! manifest overrides that (`groups = ["a", "a/b"]` and one Id list per
//! Object section), so a conversion can reproduce any original order.

use std::fs;
use std::path::Path;

use indexmap::IndexMap;
use serde::Deserialize;

use crate::diagnostic::{code, Diagnostic, Severity};
use crate::model::{
    Enum, Extra, Group, Manifest, ObjectKind, Procedure, Sequence, Table, Trigger, View,
};
use crate::project::{check_format_version, finish_tagged, shape_diag, Locator, Opened, Tagged};

pub const GROUP_FILE: &str = "group.toml";
pub const ORDER_KEY: &str = "order";

/// Content of a `group.toml`: the Group's own attributes and its Objects.
#[derive(Debug, Deserialize)]
struct GroupFile {
    display_name: Option<String>,
    comment: Option<String>,
    color: Option<String>,
    #[serde(default)]
    tables: IndexMap<String, Table>,
    #[serde(default)]
    views: IndexMap<String, View>,
    #[serde(default)]
    procedures: IndexMap<String, Procedure>,
    #[serde(default)]
    triggers: IndexMap<String, Trigger>,
    #[serde(default)]
    sequences: IndexMap<String, Sequence>,
    #[serde(default)]
    enums: IndexMap<String, Enum>,
    #[serde(flatten)]
    extra: Extra,
}

/// A Group's own attributes, as written in its `group.toml`.
#[derive(Clone)]
pub(crate) struct GroupAttrs {
    pub display_name: Option<String>,
    pub comment: Option<String>,
    pub color: Option<String>,
    pub extra: Extra,
}

/// Read one `group.toml`: its Objects (in a Manifest with only those
/// sections filled) and the Group's attributes.
pub(crate) fn parse_group_file(src: &str) -> Result<(Manifest, GroupAttrs), toml_edit::de::Error> {
    let gf: GroupFile = toml_edit::de::from_str(src)?;
    let own = Manifest {
        format_version: 0,
        generator: None,
        name: None,
        dialects: Vec::new(),
        default_layout: None,
        groups: IndexMap::new(),
        tables: gf.tables,
        views: gf.views,
        procedures: gf.procedures,
        triggers: gf.triggers,
        sequences: gf.sequences,
        enums: gf.enums,
        targets: Default::default(),
        sources: IndexMap::new(),
        extra: IndexMap::new(),
    };
    Ok((
        own,
        GroupAttrs {
            display_name: gf.display_name,
            comment: gf.comment,
            color: gf.color,
            extra: gf.extra,
        },
    ))
}

/// The sub-directories of `dir` that are Groups, by name.
pub fn group_dirs(dir: &Path) -> Vec<String> {
    let Ok(rd) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut names: Vec<String> = rd
        .filter_map(Result::ok)
        // `file_type` does not follow symlinks, so directory cycles cannot loop.
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .filter(|e| e.path().join(GROUP_FILE).is_file())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

/// A Project is split when any top-level directory is a Group.
pub fn is_split(dir: &Path) -> bool {
    !group_dirs(dir).is_empty()
}

#[derive(Default)]
pub(crate) struct Order {
    pub groups: Vec<String>,
    pub sections: IndexMap<&'static str, Vec<String>>,
}

fn read_order(loc: &Locator) -> Order {
    read_order_item(loc.manifest_doc().get(ORDER_KEY))
}

/// The `[order]` table of a manifest, if present.
pub(crate) fn read_order_item(item: Option<&toml_edit::Item>) -> Order {
    let mut order = Order::default();
    let Some(t) = item.and_then(|i| i.as_table_like()) else {
        return order;
    };
    let list = |key: &str| -> Vec<String> {
        t.get(key)
            .and_then(|i| i.as_array())
            .map(|a| {
                a.iter()
                    .filter_map(|v| v.as_str().map(String::from))
                    .collect()
            })
            .unwrap_or_default()
    };
    order.groups = list("groups");
    for kind in ObjectKind::ALL {
        order.sections.insert(kind.section(), list(kind.section()));
    }
    order
}

/// Where split files are read from: the disk, or a Session's working copies.
/// Paths are relative to the Project folder, `/` separated.
pub(crate) trait FileSource {
    fn read(&self, rel: &str) -> std::io::Result<String>;
    /// Names of the sub-directories of the Group at `parent` (empty: the
    /// root) that are Groups.
    fn group_dirs(&self, parent: &[String]) -> Vec<String>;
}

struct DiskSource<'a>(&'a Path);

impl FileSource for DiskSource<'_> {
    fn read(&self, rel: &str) -> std::io::Result<String> {
        fs::read_to_string(self.0.join(rel))
    }

    fn group_dirs(&self, parent: &[String]) -> Vec<String> {
        let dir = parent.iter().fold(self.0.to_path_buf(), |p, s| p.join(s));
        group_dirs(&dir)
    }
}

struct Loader<'a> {
    root: &'a dyn FileSource,
    loc: Locator,
    order: Order,
    diags: Vec<Diagnostic>,
}

pub(crate) fn open_split(dir: &Path, manifest_file: &str, src: &str) -> Opened {
    open_split_from(&DiskSource(dir), manifest_file, src)
}

pub(crate) fn open_split_from(root: &dyn FileSource, manifest_file: &str, src: &str) -> Opened {
    open_split_tagged(root, manifest_file, src).0
}

pub(crate) fn open_split_tagged(
    root: &dyn FileSource,
    manifest_file: &str,
    src: &str,
) -> (Opened, Tagged) {
    let failed = |d| (Opened::failed(d), Vec::new());
    let loc = match Locator::new(manifest_file, src, true) {
        Ok(l) => l,
        Err(d) => return failed(d),
    };
    if let Some(d) = check_format_version(&loc) {
        return failed(d);
    }
    let mut manifest: Manifest = match toml_edit::de::from_str(src) {
        Ok(m) => m,
        Err(e) => return failed(shape_diag(manifest_file, src, &e)),
    };
    manifest.extra.shift_remove(ORDER_KEY);
    let order = read_order(&loc);
    let mut ld = Loader {
        root,
        loc,
        order,
        diags: Vec::new(),
    };

    if let Some(first_group) = manifest.groups.keys().next().cloned() {
        let d = ld.loc.diag_in(
            0,
            Severity::Error,
            code::MIXED_STORAGE,
            "Group directories exist, so Groups cannot also be declared in the manifest; \
             a Group is a directory with a group.toml"
                .into(),
            &["groups", first_group.as_str()],
            None,
        );
        ld.diags.push(d);
        manifest.groups.clear();
    }
    // Objects at the root carry no `group`; a `group` key would contradict
    // their location.
    ld.check_membership(&mut manifest, 0, None);

    let mut groups = IndexMap::new();
    ld.load_children(&mut manifest, &mut groups, &[]);
    manifest.groups = groups;
    ld.apply_order(&mut manifest);
    finish_tagged(manifest, ld.loc, ld.diags)
}

macro_rules! for_each_kind {
    ($m:expr, $mac:ident) => {{
        $mac!($m.tables, "tables", ObjectKind::Table);
        $mac!($m.views, "views", ObjectKind::View);
        $mac!($m.procedures, "procedures", ObjectKind::Procedure);
        $mac!($m.triggers, "triggers", ObjectKind::Trigger);
        $mac!($m.sequences, "sequences", ObjectKind::Sequence);
        $mac!($m.enums, "enums", ObjectKind::Enum);
    }};
}

impl Loader<'_> {
    /// Set each Object's `group` from its location; a `group` key that says
    /// something else puts the Object in two Groups.
    fn check_membership(&mut self, m: &mut Manifest, file: usize, gid: Option<&str>) {
        macro_rules! check {
            ($map:expr, $section:literal, $kind:expr) => {
                for (id, obj) in $map.iter_mut() {
                    self.loc.register_object($section, id, file);
                    if let Some(written) = obj.group.as_deref() {
                        if Some(written) != gid {
                            let here = gid.map_or("the Project root".to_string(), |g| {
                                format!("Group `{g}`")
                            });
                            let d = self.loc.diag_in(
                                file,
                                Severity::Error,
                                code::OBJECT_IN_TWO_GROUPS,
                                format!(
                                    "{} `{id}` says it is in group `{written}` but is stored in {here}; \
                                     file location is membership",
                                    $kind.as_str()
                                ),
                                &[$section, id, "group"],
                                Some(id.clone()),
                            );
                            self.diags.push(d);
                        }
                    }
                    obj.group = gid.map(String::from);
                }
            };
        }
        for_each_kind!(m, check);
    }

    fn load_children(
        &mut self,
        into: &mut Manifest,
        groups: &mut IndexMap<String, Group>,
        parent: &[String],
    ) {
        let mut names = self.root.group_dirs(parent);
        names.sort_by_key(|n| {
            let mut path = parent.to_vec();
            path.push(n.clone());
            self.order
                .groups
                .iter()
                .position(|g| *g == path.join("/"))
                .unwrap_or(usize::MAX)
        });
        for name in names {
            let mut path = parent.to_vec();
            path.push(name.clone());
            let rel = format!("{}/{GROUP_FILE}", path.join("/"));
            if parent.contains(&name) {
                // A Group inside itself: report once and do not descend.
                let src = self.root.read(&rel).unwrap_or_default();
                if let Ok(idx) = self.loc.add_file(&rel, &src) {
                    let d = self.loc.diag_in(
                        idx,
                        Severity::Error,
                        code::GROUP_CYCLE,
                        format!(
                            "group `{name}` is nested inside itself; Groups form a strict tree"
                        ),
                        &[],
                        Some(name.clone()),
                    );
                    self.diags.push(d);
                }
                continue;
            }
            let src = match self.root.read(&rel) {
                Ok(s) => s,
                Err(e) => {
                    self.diags.push(Diagnostic {
                        severity: Severity::Error,
                        code: code::NO_PROJECT,
                        message: format!("cannot read {rel}: {e}"),
                        file: Some(rel),
                        line: None,
                        id_path: Some(name),
                    });
                    continue;
                }
            };
            let idx = match self.loc.add_file(&rel, &src) {
                Ok(i) => i,
                Err(d) => {
                    self.diags.push(d);
                    continue;
                }
            };
            let gf: GroupFile = match toml_edit::de::from_str(&src) {
                Ok(g) => g,
                Err(e) => {
                    self.diags.push(shape_diag(&rel, &src, &e));
                    continue;
                }
            };
            self.loc.register_group(path.clone(), idx);
            let mut sub_groups = IndexMap::new();
            // Objects of this Group come before those of its sub-Groups.
            let mut own = Manifest {
                format_version: 0,
                generator: None,
                name: None,
                dialects: Vec::new(),
                default_layout: None,
                groups: IndexMap::new(),
                tables: gf.tables,
                views: gf.views,
                procedures: gf.procedures,
                triggers: gf.triggers,
                sequences: gf.sequences,
                enums: gf.enums,
                targets: Default::default(),
                sources: IndexMap::new(),
                extra: IndexMap::new(),
            };
            self.check_membership(&mut own, idx, Some(&name));
            self.absorb(into, own, idx);
            self.load_children(into, &mut sub_groups, &path);
            groups.insert(
                name,
                Group {
                    display_name: gf.display_name,
                    comment: gf.comment,
                    color: gf.color,
                    groups: sub_groups,
                    extra: gf.extra,
                },
            );
        }
    }

    /// Merge a Group's Objects into the Project; an Id already present in
    /// another file is an Object in two Groups.
    fn absorb(&mut self, into: &mut Manifest, from: Manifest, file: usize) {
        macro_rules! merge {
            ($field:ident, $section:literal, $kind:expr) => {
                for (id, obj) in from.$field {
                    if into.$field.contains_key(&id) {
                        let d = self.loc.diag_in(
                            file,
                            Severity::Error,
                            code::OBJECT_IN_TWO_GROUPS,
                            format!(
                                "{} `{id}` is defined in more than one place; an Object belongs to exactly one Group",
                                $kind.as_str()
                            ),
                            &[$section, &id],
                            Some(id.clone()),
                        );
                        self.diags.push(d);
                    } else {
                        into.$field.insert(id, obj);
                    }
                }
            };
        }
        merge!(tables, "tables", ObjectKind::Table);
        merge!(views, "views", ObjectKind::View);
        merge!(procedures, "procedures", ObjectKind::Procedure);
        merge!(triggers, "triggers", ObjectKind::Trigger);
        merge!(sequences, "sequences", ObjectKind::Sequence);
        merge!(enums, "enums", ObjectKind::Enum);
    }

    /// Apply the `[order]` hints to each Object section.
    fn apply_order(&self, m: &mut Manifest) {
        macro_rules! reorder {
            ($map:expr, $section:literal, $kind:expr) => {
                if let Some(ids) = self.order.sections.get($section).filter(|v| !v.is_empty()) {
                    $map.sort_by(|a, _, b, _| {
                        let pos =
                            |k: &String| ids.iter().position(|i| i == k).unwrap_or(usize::MAX);
                        pos(a).cmp(&pos(b))
                    });
                }
            };
        }
        for_each_kind!(m, reorder);
    }
}

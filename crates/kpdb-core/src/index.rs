//! An in-memory index over a [`Manifest`]: which Objects refer to which Id
//! (foreign keys, view dependencies, triggers, enum and sequence uses) and
//! which Objects each Group holds. Impact lists, delete checks and
//! incremental validation read it instead of scanning the Project.
//!
//! The index is updated per Object: call [`Index::remove`] while the Object
//! is still in the manifest, change the manifest, then [`Index::add`].

use std::collections::{HashMap, HashSet};

use indexmap::IndexMap;

use crate::command::ReferenceKind;
use crate::model::{Group, Manifest, ObjectKind};

/// One inbound reference to an Id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct InRef {
    pub kind: ReferenceKind,
    pub owner_kind: ObjectKind,
    /// The Object that holds the reference.
    pub owner: String,
    /// `table.foreign_key`, `table.field`, or the view or trigger Id.
    pub from: String,
    /// Declaration order inside the owner (foreign key or Field position).
    pub seq: u32,
}

#[derive(Debug, Default)]
pub(crate) struct Index {
    inbound: HashMap<String, Vec<InRef>>,
    members: HashMap<String, HashSet<(ObjectKind, String)>>,
    groups: HashSet<String>,
}

fn group_ids(groups: &IndexMap<String, Group>, out: &mut HashSet<String>) {
    for (id, g) in groups {
        out.insert(id.clone());
        group_ids(&g.groups, out);
    }
}

impl Index {
    pub fn build(m: &Manifest) -> Index {
        let mut ix = Index::default();
        ix.set_groups(m);
        for (id, kind) in m.objects() {
            ix.add(m, kind, id);
        }
        ix
    }

    /// Re-read the Group tree (it is small).
    pub fn set_groups(&mut self, m: &Manifest) {
        self.groups.clear();
        group_ids(&m.groups, &mut self.groups);
    }

    pub fn groups(&self) -> &HashSet<String> {
        &self.groups
    }

    /// The Objects whose `group` is `group`.
    pub fn members(&self, group: &str) -> impl Iterator<Item = &(ObjectKind, String)> {
        self.members.get(group).into_iter().flatten()
    }

    /// Everything that refers to `id`, unordered.
    pub fn inbound(&self, id: &str) -> &[InRef] {
        self.inbound.get(id).map_or(&[], Vec::as_slice)
    }

    /// The references an Object holds: (target Id, reference).
    fn outbound(m: &Manifest, kind: ObjectKind, id: &str) -> Vec<(String, InRef)> {
        let r = |kind, owner_kind, from: String, seq| InRef {
            kind,
            owner_kind,
            owner: id.to_string(),
            from,
            seq,
        };
        let mut out = Vec::new();
        match kind {
            ObjectKind::Table => {
                let Some(t) = m.tables.get(id) else {
                    return out;
                };
                for (i, (fk_id, fk)) in t.foreign_keys.iter().enumerate() {
                    out.push((
                        fk.references.clone(),
                        r(
                            ReferenceKind::ForeignKey,
                            kind,
                            format!("{id}.{fk_id}"),
                            i as u32,
                        ),
                    ));
                }
                for (i, (fid, f)) in t.fields.iter().enumerate() {
                    if let Some(e) = &f.enum_ref {
                        out.push((
                            e.clone(),
                            r(
                                ReferenceKind::EnumField,
                                kind,
                                format!("{id}.{fid}"),
                                i as u32,
                            ),
                        ));
                    }
                    if let Some(s) = f.default.as_ref().and_then(|d| d.sequence.as_ref()) {
                        out.push((
                            s.clone(),
                            r(
                                ReferenceKind::SequenceDefault,
                                kind,
                                format!("{id}.{fid}"),
                                i as u32,
                            ),
                        ));
                    }
                }
            }
            ObjectKind::View => {
                if let Some(v) = m.views.get(id) {
                    for (i, d) in v.depends_on.iter().enumerate() {
                        out.push((
                            d.clone(),
                            r(
                                ReferenceKind::ViewDependency,
                                kind,
                                id.to_string(),
                                i as u32,
                            ),
                        ));
                    }
                }
            }
            ObjectKind::Trigger => {
                if let Some(t) = m.triggers.get(id) {
                    out.push((
                        t.table.clone(),
                        r(ReferenceKind::Trigger, kind, id.to_string(), 0),
                    ));
                }
            }
            ObjectKind::Procedure | ObjectKind::Sequence | ObjectKind::Enum => {}
        }
        out
    }

    fn group_of(m: &Manifest, kind: ObjectKind, id: &str) -> Option<String> {
        match kind {
            ObjectKind::Table => m.tables.get(id)?.group.clone(),
            ObjectKind::View => m.views.get(id)?.group.clone(),
            ObjectKind::Procedure => m.procedures.get(id)?.group.clone(),
            ObjectKind::Trigger => m.triggers.get(id)?.group.clone(),
            ObjectKind::Sequence => m.sequences.get(id)?.group.clone(),
            ObjectKind::Enum => m.enums.get(id)?.group.clone(),
        }
    }

    /// Record an Object that is in `m` now.
    pub fn add(&mut self, m: &Manifest, kind: ObjectKind, id: &str) {
        for (target, r) in Self::outbound(m, kind, id) {
            self.inbound.entry(target).or_default().push(r);
        }
        if let Some(g) = Self::group_of(m, kind, id) {
            self.members
                .entry(g)
                .or_default()
                .insert((kind, id.to_string()));
        }
    }

    /// Forget an Object; call it while the Object is still in `m`.
    pub fn remove(&mut self, m: &Manifest, kind: ObjectKind, id: &str) {
        for (target, _) in Self::outbound(m, kind, id) {
            if let Some(list) = self.inbound.get_mut(&target) {
                list.retain(|r| !(r.owner == id && r.owner_kind == kind));
                if list.is_empty() {
                    self.inbound.remove(&target);
                }
            }
        }
        if let Some(g) = Self::group_of(m, kind, id) {
            if let Some(set) = self.members.get_mut(&g) {
                set.remove(&(kind, id.to_string()));
                if set.is_empty() {
                    self.members.remove(&g);
                }
            }
        }
    }
}

/// The position of an Object in its section, for ordering results.
pub(crate) fn position(m: &Manifest, kind: ObjectKind, id: &str) -> usize {
    let pos = match kind {
        ObjectKind::Table => m.tables.get_index_of(id),
        ObjectKind::View => m.views.get_index_of(id),
        ObjectKind::Procedure => m.procedures.get_index_of(id),
        ObjectKind::Trigger => m.triggers.get_index_of(id),
        ObjectKind::Sequence => m.sequences.get_index_of(id),
        ObjectKind::Enum => m.enums.get_index_of(id),
    };
    pos.unwrap_or(usize::MAX)
}

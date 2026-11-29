//! Auto-arrange glue: turns a resolved Project into the plain input of the
//! `kpdb-arrange` crate and the result into an [`ArrangeLayout`] command.
//!
//! The plan is built from an immutable snapshot (`&Project` and a
//! [`Resolved`]) and owns all its data, so [`ArrangePlan::run`] can run on
//! another thread while the Session keeps being used; nothing changes until
//! the resulting command is applied.

use std::collections::BTreeMap;

pub use kpdb_arrange::{Cancelled, Options, Progress};
use kpdb_arrange::{Input, Kind, Link, Node};

use crate::command::{ArrangeLayout, ArrangedEntry};
use crate::diagnostic::{Diagnostic, Severity};
use crate::layout::{NodeKind, Resolved};
use crate::project::Project;

/// Diagnostic codes of auto-arrange (KP1000-KP1049).
pub mod codes {
    /// The Id to arrange is not a Group.
    pub const NOT_A_GROUP: &str = "KP1000";
    /// The arrangement was cancelled; nothing was changed.
    pub const CANCELLED: &str = "KP1001";
    /// The Layout name is not valid.
    pub const INVALID_LAYOUT: &str = "KP1002";
}

fn error(code: &'static str, message: String) -> Diagnostic {
    Diagnostic {
        severity: Severity::Error,
        code,
        message,
        file: None,
        line: None,
        id_path: None,
    }
}

/// Where the anchor of the arranged root Group goes (subtree mode).
struct RootAnchor {
    id: String,
    parent: Option<String>,
    x: i64,
    y: i64,
}

/// Everything needed to arrange, owned.
pub struct ArrangePlan {
    layout: String,
    input: Input,
    ids: Vec<String>,
    parents: Vec<Option<String>>,
    root: Option<RootAnchor>,
}

impl ArrangePlan {
    /// Plan the arrangement of the whole Project (`group` is `None`) or of
    /// the subtree of one Group, writing into Layout `layout`. With
    /// `keep_existing` only nodes without a position in `resolved` are
    /// placed.
    pub fn new(
        project: &Project,
        resolved: &Resolved,
        layout: &str,
        group: Option<&str>,
        keep_existing: bool,
    ) -> Result<ArrangePlan, Diagnostic> {
        if !crate::layout::valid_name(layout) {
            return Err(error(
                codes::INVALID_LAYOUT,
                format!("`{layout}` is not a valid Layout name"),
            ));
        }
        let index: BTreeMap<&str, usize> = resolved
            .nodes
            .keys()
            .enumerate()
            .map(|(i, k)| (k.as_str(), i))
            .collect();
        let mut nodes = Vec::with_capacity(resolved.nodes.len());
        let mut ids = Vec::with_capacity(resolved.nodes.len());
        let mut parents = Vec::with_capacity(resolved.nodes.len());
        for n in resolved.nodes.values() {
            nodes.push(Node {
                id: n.id.clone(),
                parent: n.parent.as_deref().and_then(|p| index.get(p).copied()),
                kind: match n.kind {
                    NodeKind::Group => Kind::Group {
                        collapsed: n.collapsed,
                    },
                    NodeKind::Object(_) => Kind::Leaf {
                        w: n.rect.w,
                        h: n.rect.h,
                    },
                },
                existing: n.stored.then_some((n.x, n.y)),
            });
            ids.push(n.id.clone());
            parents.push(n.parent.clone());
        }
        let root = match group {
            None => None,
            Some(g) => {
                let Some(&i) = index.get(g) else {
                    return Err(error(
                        crate::command::codes::NOT_FOUND,
                        format!("no Group with Id `{g}`"),
                    ));
                };
                let n = &resolved.nodes[g];
                if n.kind != NodeKind::Group {
                    return Err(error(
                        codes::NOT_A_GROUP,
                        format!("`{g}` is not a Group"),
                    ));
                }
                // The Group's box keeps its top-left corner where it is.
                Some((
                    i,
                    RootAnchor {
                        id: g.to_string(),
                        parent: n.parent.clone(),
                        x: n.x + (n.rect.x - n.abs_x),
                        y: n.y + (n.rect.y - n.abs_y),
                    },
                ))
            }
        };
        let mut links = Vec::new();
        let mut link = |from: &str, to: &str| {
            if let (Some(&a), Some(&b)) = (index.get(from), index.get(to)) {
                if a != b {
                    links.push(Link { a, b, weight: 1 });
                }
            }
        };
        let m = &project.manifest;
        for (id, t) in &m.tables {
            for fk in t.foreign_keys.values() {
                link(id, &fk.references);
            }
        }
        for (id, v) in &m.views {
            for d in &v.depends_on {
                link(id, d);
            }
        }
        for (id, t) in &m.triggers {
            link(id, &t.table);
        }
        Ok(ArrangePlan {
            layout: layout.to_string(),
            input: Input {
                nodes,
                links,
                root: root.as_ref().map(|r| r.0),
                keep_existing,
            },
            ids,
            parents,
            root: root.map(|r| r.1),
        })
    }

    /// Number of Groups and Objects in the plan's snapshot.
    pub fn node_count(&self) -> usize {
        self.ids.len()
    }

    /// Run the arrangement. Polls `opts.cancel` and reports `opts.progress`.
    /// Fails with KP1001 when cancelled.
    pub fn run(&self, opts: &mut Options) -> Result<ArrangeLayout, Diagnostic> {
        let out = kpdb_arrange::arrange_with(&self.input, opts).map_err(|Cancelled| {
            error(codes::CANCELLED, "arranging was cancelled".to_string())
        })?;
        let mut entries = Vec::new();
        if let (Some(r), true) = (&self.root, !self.input.keep_existing) {
            entries.push(ArrangedEntry {
                id: r.id.clone(),
                parent: r.parent.clone(),
                x: r.x,
                y: r.y,
            });
        }
        for (i, p) in out.placements.iter().enumerate() {
            if let Some(p) = p.filter(|p| p.placed) {
                entries.push(ArrangedEntry {
                    id: self.ids[i].clone(),
                    parent: self.parents[i].clone(),
                    x: p.x,
                    y: p.y,
                });
            }
        }
        Ok(ArrangeLayout {
            layout: self.layout.clone(),
            entries,
        })
    }
}

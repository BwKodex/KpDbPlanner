//! The three-way merge (ADR 0003): Source (or code) vs Project vs Baseline,
//! per Id and per attribute. Source-agnostic and reusable by import and
//! sync: it sees only [`ObjectState`]s, never SQL, Django or EF.
//!
//! An [`ObjectState`] is an Object flattened into *elements* (`""` for the
//! Object itself, `field:<id>`, `index:<id>`, ... for its parts), each a map
//! of attribute name to [`Val`]. An absent attribute is simply not in the
//! map. Only attributes a Source can supply belong in a state; anything
//! else (display names, Groups, Layouts, overrides) is Project-only and is
//! never compared, so it can never be touched.
//!
//! Rules for one attribute with Baseline `b`, Project `p`, Source `s`:
//! * `s == b`: the Source did not change it; the Project keeps its value;
//! * `p == s`: both made the same change; nothing to do;
//! * `p == b`: only the Source changed it; take the Source's value;
//! * otherwise both changed it differently: a [`Conflict`], resolved by a
//!   [`Resolution`] when one is given, else reported and left alone.
//!
//! Whole elements and whole Objects follow the same rules, so "removed in
//! the Source but edited in the Project" is a conflict, not a deletion.

mod state;

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

pub use state::{state_of, ObjectState};

/// An attribute value.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Val {
    Str(String),
    Int(i64),
    Float(f64),
    Bool(bool),
    List(Vec<String>),
}

impl std::fmt::Display for Val {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Val::Str(s) => write!(f, "{s}"),
            Val::Int(i) => write!(f, "{i}"),
            Val::Float(x) => write!(f, "{x}"),
            Val::Bool(b) => write!(f, "{b}"),
            Val::List(l) => write!(f, "({})", l.join(", ")),
        }
    }
}

/// The attributes of one element.
pub type Attrs = BTreeMap<String, Val>;

/// One change to apply to an existing Object.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "edit", rename_all = "snake_case")]
pub enum Edit {
    /// Set (`to`) or remove (`None`) one attribute of an element.
    Set {
        element: String,
        attr: String,
        from: Option<Val>,
        to: Option<Val>,
    },
    AddElement {
        element: String,
        attrs: Attrs,
    },
    RemoveElement {
        element: String,
    },
}

impl Edit {
    pub fn describe(&self) -> String {
        let show = |v: &Option<Val>| v.as_ref().map_or("(none)".to_string(), |v| v.to_string());
        let place = |e: &str| {
            if e.is_empty() {
                String::new()
            } else {
                format!("{} ", e.replace(':', " "))
            }
        };
        match self {
            Edit::Set {
                element,
                attr,
                from,
                to,
            } => format!("{}{attr}: {} -> {}", place(element), show(from), show(to)),
            Edit::AddElement { element, .. } => format!("add {}", element.replace(':', " ")),
            Edit::RemoveElement { element } => format!("remove {}", element.replace(':', " ")),
        }
    }
}

/// How to settle a conflict.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Resolution {
    /// Take the Source's value (or its removal / re-creation).
    Source,
    /// Keep the Project's.
    Project,
}

/// Resolutions by conflict key, with an optional default for the rest.
#[derive(Debug, Clone, Default)]
pub struct Resolutions {
    pub by_key: BTreeMap<String, Resolution>,
    pub default: Option<Resolution>,
}

impl Resolutions {
    fn get(&self, key: &str) -> Option<Resolution> {
        self.by_key.get(key).copied().or(self.default)
    }
}

/// The same attribute (or element, or Object) changed on both sides.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Conflict {
    /// Stable name for resolving it: `<id>`, `<id>/<attr>`,
    /// `<id>/<element>` or `<id>/<element>/<attr>`.
    pub key: String,
    pub id: String,
    pub element: String,
    pub attr: Option<String>,
    pub base: Option<String>,
    pub project: Option<String>,
    pub source: Option<String>,
    pub message: String,
}

/// What a merge does to the Object as a whole.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    None,
    /// Create it (new in the Source, or re-created by a resolution).
    Add,
    /// Delete it.
    Remove,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ObjectMerge {
    pub action: Action,
    /// Attribute and element edits when the Object stays.
    pub edits: Vec<Edit>,
    /// Conflicts left for the user (those without a resolution).
    pub conflicts: Vec<Conflict>,
}

/// Attributes that only make sense for a particular `type`.
const TYPE_DEPENDENT: &[&str] = &["bits", "length", "precision", "scale", "timezone", "enum"];

fn show(v: Option<&Val>) -> Option<String> {
    v.map(ToString::to_string)
}

fn element_text(e: &Attrs) -> String {
    e.iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// Merge one Object. `base` is the Baseline's state, `project` the
/// Project's, `source` the Source's; `None` means the Object is absent there.
pub fn merge_object(
    id: &str,
    base: Option<&ObjectState>,
    project: Option<&ObjectState>,
    source: Option<&ObjectState>,
    res: &Resolutions,
) -> ObjectMerge {
    let mut out = ObjectMerge {
        action: Action::None,
        edits: Vec::new(),
        conflicts: Vec::new(),
    };
    let whole = |out: &mut ObjectMerge, message: String, on_source: Action| {
        let c = Conflict {
            key: id.to_string(),
            id: id.to_string(),
            element: String::new(),
            attr: None,
            base: None,
            project: None,
            source: None,
            message,
        };
        match res.get(&c.key) {
            Some(Resolution::Source) => out.action = on_source,
            Some(Resolution::Project) => {}
            None => out.conflicts.push(c),
        }
    };
    match (project, source) {
        (_, None) => {
            if let (Some(b), Some(p)) = (base, project) {
                if b == p {
                    out.action = Action::Remove;
                } else {
                    whole(
                        &mut out,
                        format!("`{id}` was removed from the Source but changed in the Project"),
                        Action::Remove,
                    );
                }
            }
        }
        (None, Some(s)) => match base {
            None => out.action = Action::Add,
            Some(b) if b == s => {}
            Some(_) => whole(
                &mut out,
                format!("`{id}` was deleted in the Project but changed in the Source"),
                Action::Add,
            ),
        },
        (Some(p), Some(s)) => merge_elements(id, base, p, s, res, &mut out),
    }
    out
}

fn merge_elements(
    id: &str,
    base: Option<&ObjectState>,
    project: &ObjectState,
    source: &ObjectState,
    res: &Resolutions,
    out: &mut ObjectMerge,
) {
    let empty = ObjectState::default();
    let base = base.unwrap_or(&empty);
    let keys: BTreeSet<&String> = base
        .elements
        .keys()
        .chain(project.elements.keys())
        .chain(source.elements.keys())
        .collect();
    for e in keys {
        let (b, p, s) = (
            base.elements.get(e),
            project.elements.get(e),
            source.elements.get(e),
        );
        if s == b || p == s {
            continue;
        }
        let name = e.replace(':', " ");
        let whole = |out: &mut ObjectMerge, message: String, edit: Edit| {
            let c = Conflict {
                key: format!("{id}/{e}"),
                id: id.to_string(),
                element: e.clone(),
                attr: None,
                base: b.map(element_text),
                project: p.map(element_text),
                source: s.map(element_text),
                message,
            };
            match res.get(&c.key) {
                Some(Resolution::Source) => out.edits.push(edit),
                Some(Resolution::Project) => {}
                None => out.conflicts.push(c),
            }
        };
        match (b, p, s) {
            (_, Some(_), None) if p == b => {
                out.edits.push(Edit::RemoveElement { element: e.clone() })
            }
            (_, None, Some(s)) if p == b => out.edits.push(Edit::AddElement {
                element: e.clone(),
                attrs: s.clone(),
            }),
            (_, Some(_), None) => whole(
                out,
                format!("{id}: {name} was removed from the Source but changed in the Project"),
                Edit::RemoveElement { element: e.clone() },
            ),
            (_, None, Some(s)) => whole(
                out,
                format!("{id}: {name} was deleted in the Project but changed in the Source"),
                Edit::AddElement {
                    element: e.clone(),
                    attrs: s.clone(),
                },
            ),
            (_, Some(pa), Some(sa)) => {
                let none = Attrs::new();
                let ba = b.unwrap_or(&none);
                let attrs: BTreeSet<&String> =
                    ba.keys().chain(pa.keys()).chain(sa.keys()).collect();
                // Attributes of one element depend on each other (a length
                // means nothing on a changed type), so an unresolved
                // conflict holds back the element's other edits too.
                let (edits_before, conflicts_before) = (out.edits.len(), out.conflicts.len());
                let mut kept_type = false;
                for a in attrs {
                    let (bv, pv, sv) = (ba.get(a), pa.get(a), sa.get(a));
                    if sv == bv || pv == sv {
                        continue;
                    }
                    let edit = Edit::Set {
                        element: e.clone(),
                        attr: a.clone(),
                        from: pv.cloned(),
                        to: sv.cloned(),
                    };
                    if pv == bv {
                        out.edits.push(edit);
                        continue;
                    }
                    let key = if e.is_empty() {
                        format!("{id}/{a}")
                    } else {
                        format!("{id}/{e}/{a}")
                    };
                    let c = Conflict {
                        key,
                        id: id.to_string(),
                        element: e.clone(),
                        attr: Some(a.clone()),
                        base: show(bv),
                        project: show(pv),
                        source: show(sv),
                        message: format!(
                            "{id}: {}{a} changed on both sides: Project `{}`, Source `{}` (was `{}`)",
                            if e.is_empty() { String::new() } else { format!("{name} ") },
                            show(pv).unwrap_or_else(|| "(none)".into()),
                            show(sv).unwrap_or_else(|| "(none)".into()),
                            show(bv).unwrap_or_else(|| "(none)".into()),
                        ),
                    };
                    match res.get(&c.key) {
                        Some(Resolution::Source) => out.edits.push(edit),
                        Some(Resolution::Project) => {
                            kept_type |= a == "type";
                        }
                        None => out.conflicts.push(c),
                    }
                }
                if out.conflicts.len() > conflicts_before {
                    out.edits.truncate(edits_before);
                } else if kept_type {
                    // the Project keeps its type: the Source's changes to
                    // what only makes sense for another type do not apply
                    let mut i = edits_before;
                    while i < out.edits.len() {
                        match &out.edits[i] {
                            Edit::Set { attr, .. } if TYPE_DEPENDENT.contains(&attr.as_str()) => {
                                out.edits.remove(i);
                            }
                            _ => i += 1,
                        }
                    }
                }
            }
            (_, None, None) => {}
        }
    }
}

//! Target-agnostic parts of two-way sync (ADR 0003): the three-way merge in
//! both directions, the sync Baseline file (`sync/<target>.sync.toml`) and
//! the all-or-nothing writing of files. Django sync builds on it; EF sync
//! can reuse all of it.
//!
//! A sync sees three *sides* per Object Id, each as an
//! [`ObjectState`](crate::merge::ObjectState) (elements of attributes):
//! the **Project**, the **code** and the **Baseline** (what both agreed on
//! last time). All three are in the space of what the Target can express,
//! so Project-only data never shows up as a difference.
//!
//! * [`merge_both`] runs the three-way merge twice, once to bring the code's
//!   changes into the Project and once to bring the Project's into the code,
//!   and reports each same-attribute change once as a conflict;
//! * [`settle`] computes the next Baseline from the states *after* applying:
//!   what both sides agree on is recorded; what is still undecided (an
//!   unresolved conflict, a deletion that was not allowed) keeps its old
//!   Baseline value so it comes back next time;
//! * [`commit`] writes files all-or-nothing.

mod baseline;
pub mod commit;
mod settle;

use std::collections::BTreeMap;

pub use baseline::{path_for, StateBaseline};
pub use settle::settle;

use crate::merge::{merge_object, Conflict, ObjectMerge, ObjectState, Resolution, Resolutions};

/// One side of a sync.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    Project,
    Code,
}

impl Side {
    pub fn parse(s: &str) -> Option<Side> {
        match s {
            "project" => Some(Side::Project),
            "code" => Some(Side::Code),
            _ => None,
        }
    }
}

/// Which side wins each conflict: by conflict key, with a default for the
/// rest (`--prefer project|code`). Unlisted conflicts are reported and left
/// alone.
#[derive(Debug, Clone, Default)]
pub struct Preferences {
    pub by_key: BTreeMap<String, Side>,
    pub default: Option<Side>,
}

impl Preferences {
    /// The [`Resolutions`] of a merge whose "Source" is `source_is`.
    fn resolutions(&self, source_is: Side) -> Resolutions {
        let map = |s: Side| {
            if s == source_is {
                Resolution::Source
            } else {
                Resolution::Project
            }
        };
        Resolutions {
            by_key: self
                .by_key
                .iter()
                .map(|(k, s)| (k.clone(), map(*s)))
                .collect(),
            default: self.default.map(map),
        }
    }
}

/// The result of merging one Object in both directions.
#[derive(Debug)]
pub struct Merged {
    /// What to change in the Project (the code's side of the story).
    pub to_project: ObjectMerge,
    /// What to change in the code (the Project's side of the story).
    pub to_code: ObjectMerge,
    /// Same-attribute changes, in terms of Project and code; unresolved
    /// ones only.
    pub conflicts: Vec<Conflict>,
}

fn in_code_terms(mut c: Conflict) -> Conflict {
    c.message = c.message.replace("Source", "code");
    c
}

/// Merge Object `id` of the Baseline `base`, the Project `project` and the
/// code `code` (`None`: absent on that side), in both directions.
pub fn merge_both(
    id: &str,
    base: Option<&ObjectState>,
    project: Option<&ObjectState>,
    code: Option<&ObjectState>,
    prefs: &Preferences,
) -> Merged {
    // Merging code into the Project: the code is the "Source".
    let mut to_project = merge_object(id, base, project, code, &prefs.resolutions(Side::Code));
    // Merging the Project into the code: the Project is the "Source".
    let mut to_code = merge_object(id, base, code, project, &prefs.resolutions(Side::Project));
    let conflicts = std::mem::take(&mut to_project.conflicts)
        .into_iter()
        .map(in_code_terms)
        .collect();
    to_code.conflicts.clear();
    Merged {
        to_project,
        to_code,
        conflicts,
    }
}

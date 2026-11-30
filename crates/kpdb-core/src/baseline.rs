//! Baselines of Sources. A Baseline is the stored snapshot of what a Source
//! held the last time it was imported, with the Id each Object got. It lives
//! in `sync/<source>.baseline.toml` (Targets use `sync/<target>.sync.toml`,
//! ADR 0003) and is written in the same undoable step as the Plan it
//! belongs to. Re-import (a three-way merge) compares Source, Project and
//! Baseline per Id.
//!
//! A Baseline also reserves Ids: while one still lists an Id, adding a new
//! Object with that Id warns (KP0600).

use std::cell::OnceCell;
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use indexmap::IndexMap;
use serde::{Deserialize, Serialize};

use crate::command::IdReservations;
use crate::diagnostic::{Diagnostic, Severity};
use crate::import::model::SourceObject;

pub const SYNC_DIR: &str = "sync";
const SUFFIX: &str = ".baseline.toml";

/// Path of the Baseline file of Source `source`, relative to the Project.
///
/// The name is a manifest key and untrusted: it goes through
/// [`crate::names::file_component`], so the path stays inside `sync/`.
pub fn path_for(source: &str) -> String {
    format!(
        "{SYNC_DIR}/{}{SUFFIX}",
        crate::names::file_component(source)
    )
}

/// The Source name a Baseline path belongs to.
pub fn source_of(path: &str) -> Option<&str> {
    path.strip_prefix(SYNC_DIR)?
        .strip_prefix('/')?
        .strip_suffix(SUFFIX)
}

/// The snapshot of one Source.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Baseline {
    /// The Format version of the Project folder (set by migration).
    pub format_version: u32,
    /// The Source's name (a key of `[sources]` in the manifest).
    pub source: String,
    pub dialect: String,
    /// Database schema to the Id of the top-level Group it became.
    #[serde(default)]
    pub groups: IndexMap<String, String>,
    /// Object Id to what the Source held for it.
    #[serde(default)]
    pub objects: IndexMap<String, SourceObject>,
}

impl Baseline {
    pub fn new(source: &str, dialect: &str) -> Baseline {
        Baseline {
            format_version: crate::project::CURRENT_FORMAT_VERSION,
            source: source.to_string(),
            dialect: dialect.to_string(),
            groups: IndexMap::new(),
            objects: IndexMap::new(),
        }
    }

    pub fn to_toml(&self) -> String {
        toml_edit::ser::to_string_pretty(self).expect("a Baseline serialises to TOML")
    }

    pub fn parse(text: &str) -> Result<Baseline, String> {
        toml_edit::de::from_str(text).map_err(|e| e.to_string())
    }
}

/// Read every `sync/*.baseline.toml` of a Project folder (unreadable files
/// are reported, not fatal).
pub(crate) fn read_dir(dir: &Path) -> (BTreeMap<String, String>, Vec<Diagnostic>) {
    let mut texts = BTreeMap::new();
    let mut diags = Vec::new();
    let Ok(rd) = fs::read_dir(dir.join(SYNC_DIR)) else {
        return (texts, diags);
    };
    let mut names: Vec<String> = rd
        .filter_map(Result::ok)
        .filter(|e| e.path().is_file())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.ends_with(SUFFIX))
        .collect();
    names.sort();
    for n in names {
        let rel = format!("{SYNC_DIR}/{n}");
        match fs::read_to_string(dir.join(&rel)) {
            Ok(t) => {
                texts.insert(rel, t);
            }
            Err(e) => diags.push(Diagnostic {
                severity: Severity::Warning,
                code: crate::import::codes::BAD_BASELINE,
                message: format!("Baseline `{rel}` cannot be read ({e})"),
                file: Some(rel),
                line: None,
                id_path: None,
            }),
        }
    }
    (texts, diags)
}

/// The Ids Baselines still list, as [`IdReservations`].
pub struct BaselineReservations<'a> {
    texts: &'a BTreeMap<String, String>,
    index: OnceCell<BTreeMap<String, Vec<String>>>,
}

impl<'a> BaselineReservations<'a> {
    /// `texts` are the Project's files by relative path.
    pub fn new(texts: &'a BTreeMap<String, String>) -> Self {
        BaselineReservations {
            texts,
            index: OnceCell::new(),
        }
    }

    fn index(&self) -> &BTreeMap<String, Vec<String>> {
        self.index.get_or_init(|| {
            let mut idx: BTreeMap<String, Vec<String>> = BTreeMap::new();
            for (path, text) in self.texts {
                let Some(source) = source_of(path) else {
                    continue;
                };
                let Ok(doc) = text.parse::<toml_edit::DocumentMut>() else {
                    continue;
                };
                let Some(objects) = doc.get("objects").and_then(|o| o.as_table_like()) else {
                    continue;
                };
                for (id, _) in objects.iter() {
                    idx.entry(id.to_string())
                        .or_default()
                        .push(format!("Baseline \"{source}\""));
                }
            }
            idx
        })
    }
}

impl IdReservations for BaselineReservations<'_> {
    fn references(&self, id: &str) -> Vec<String> {
        self.index().get(id).cloned().unwrap_or_default()
    }
}

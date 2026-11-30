//! The sync Baseline of a Target: `sync/<target>.sync.toml`, the states both
//! sides agreed on at the last successful sync, per Object Id.
//!
//! ```toml
//! format_version = 1
//! target = "django"
//!
//! [objects.customer.""]            # the Object itself
//! db_name = "customer"
//!
//! [objects.customer."field:name"]  # one element: `field:<id>`, `index:<id>`...
//! type = "string"
//! length = 40
//! ```

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::merge::{Attrs, ObjectState};

/// Path of the sync Baseline of `target`, relative to the Project.
pub fn path_for(target: &str) -> String {
    format!(
        "{}/{}.sync.toml",
        crate::baseline::SYNC_DIR,
        crate::names::file_component(target)
    )
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct StateBaseline {
    pub target: String,
    pub objects: BTreeMap<String, ObjectState>,
}

#[derive(Serialize, Deserialize)]
struct File {
    format_version: u32,
    target: String,
    #[serde(default)]
    objects: BTreeMap<String, BTreeMap<String, Attrs>>,
}

impl StateBaseline {
    pub fn new(target: &str) -> StateBaseline {
        StateBaseline {
            target: target.to_string(),
            objects: BTreeMap::new(),
        }
    }

    pub fn to_toml(&self) -> String {
        let file = File {
            format_version: crate::project::CURRENT_FORMAT_VERSION,
            target: self.target.clone(),
            objects: self
                .objects
                .iter()
                .map(|(id, st)| (id.clone(), st.elements.clone()))
                .collect(),
        };
        toml_edit::ser::to_string_pretty(&file).expect("a sync Baseline serialises to TOML")
    }

    pub fn parse(text: &str) -> Result<StateBaseline, String> {
        let file: File = toml_edit::de::from_str(text).map_err(|e| e.to_string())?;
        Ok(StateBaseline {
            target: file.target,
            objects: file
                .objects
                .into_iter()
                .map(|(id, elements)| (id, ObjectState { elements }))
                .collect(),
        })
    }
}

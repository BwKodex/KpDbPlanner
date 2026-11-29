//! Layout commands and the Session's view of Layouts.

use std::collections::BTreeMap;

use super::Session;
use crate::diagnostic::{Diagnostic, Severity};
use crate::layout::{self, codes, Resolved};
use crate::project::Project;

/// The Layout shown on open: the manifest's default, else `default` when
/// that file exists, else none (pure auto-placement).
pub(super) fn initial_layout(project: &Project, texts: &BTreeMap<String, String>) -> Option<String> {
    match &project.manifest.default_layout {
        Some(n) => Some(n.clone()),
        None => texts
            .contains_key(&layout::path_of("default"))
            .then(|| "default".to_string()),
    }
}

impl Session {
    /// The Layout the visualiser shows, if any.
    pub fn active_layout(&self) -> Option<&str> {
        self.active_layout.as_deref()
    }

    /// Show another Layout (or none). Writes nothing.
    pub fn set_active_layout(&mut self, name: Option<&str>) {
        self.active_layout = name.map(String::from);
    }

    /// Names of the Layout files the Session holds, sorted.
    pub fn layout_names(&self) -> Vec<String> {
        self.texts
            .keys()
            .filter_map(|p| layout::name_of(p))
            .map(String::from)
            .collect()
    }

    /// The Project arranged by the active Layout. Only that one file is
    /// parsed. Never fails: a Layout that does not parse gives
    /// auto-placement and a Diagnostic in `diagnostics`.
    pub fn layout(&self) -> Resolved {
        self.resolve_layout(self.active_layout.as_deref())
    }

    /// The Project arranged by the Layout `name` (`None`: auto-placement).
    pub fn resolve_layout(&self, name: Option<&str>) -> Resolved {
        let text = name.and_then(|n| self.texts.get(&layout::path_of(n)));
        let mut r = layout::resolve(self.project(), name, text.map(String::as_str));
        let mut diags = self.load_diags.clone();
        if let Some(n) = name {
            if text.is_none() && self.project().manifest.default_layout.as_deref() == Some(n) {
                diags.push(Diagnostic {
                    severity: Severity::Warning,
                    code: codes::MISSING,
                    message: format!(
                        "the default Layout `{n}` has no file; using automatic placement"
                    ),
                    file: Some(layout::path_of(n)),
                    line: None,
                    id_path: None,
                });
            }
        }
        diags.append(&mut r.diagnostics);
        r.diagnostics = diags;
        r
    }
}

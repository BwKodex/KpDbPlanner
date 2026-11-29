use std::collections::HashMap;
use std::path::Path;
use std::sync::{Mutex, MutexGuard};

use kpdb_core::command::Session;
use kpdb_core::color::Theme;
use kpdb_core::layout::NodeKind;
use kpdb_core::model::ObjectKind;
use kpdb_core::Diagnostic;

use crate::dto::*;

/// No Project is open.
pub const NO_PROJECT: &str = "KP1500";

/// The one Project the app holds, behind a lock so commands run one at a
/// time (the core is synchronous; see the spec's architecture section).
pub struct AppCore {
    session: Mutex<Option<Session>>,
}

impl Default for AppCore {
    fn default() -> Self {
        Self::new()
    }
}

fn error(code: &str, message: &str) -> CommandError {
    CommandError {
        diagnostics: vec![DiagnosticDto {
            severity: "error".into(),
            code: code.into(),
            message: message.into(),
            file: None,
            line: None,
            id_path: None,
        }],
    }
}

fn dto(d: &Diagnostic) -> DiagnosticDto {
    DiagnosticDto {
        severity: d.severity.as_str().into(),
        code: d.code.into(),
        message: d.message.clone(),
        file: d.file.clone(),
        line: d.line,
        id_path: d.id_path.clone(),
    }
}

fn status(s: &Session) -> Status {
    let errors = s.diagnostics().iter().filter(|d| d.is_error()).count();
    Status {
        dirty: s.is_dirty(),
        can_undo: s.can_undo(),
        can_redo: s.can_redo(),
        errors: errors as u32,
        warnings: (s.diagnostics().len() - errors) as u32,
    }
}

fn group_tree(listing: &kpdb_core::view::Listing, parent: Option<&str>) -> Vec<GroupNode> {
    listing
        .groups
        .iter()
        .filter(|g| g.parent.as_deref() == parent)
        .map(|g| GroupNode {
            id: g.id.clone(),
            display_name: g.display_name.clone(),
            children: group_tree(listing, Some(&g.id)),
        })
        .collect()
}

fn summary(s: &Session) -> ProjectSummary {
    let project = s.project();
    let listing = project.list(None);
    let objects = listing
        .objects
        .iter()
        .map(|o| ObjectHeader {
            id: o.id.clone(),
            kind: o.kind.into(),
            group: o.group.clone(),
            db_name: o.db_name.clone(),
            display_name: o.display_name.clone(),
            field_count: project
                .manifest
                .tables
                .get(&o.id)
                .map(|t| t.fields.len() as u32),
        })
        .collect();
    let dir = s.dir();
    ProjectSummary {
        path: dir.to_string_lossy().into_owned(),
        name: dir
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default(),
        groups: group_tree(&listing, None),
        objects,
        layout: s.active_layout().map(String::from),
        layouts: s.layout_names(),
        status: status(s),
    }
}

fn scene(s: &Session, theme: ThemeName) -> Scene {
    let core_theme = match theme {
        ThemeName::Light => Theme::Light,
        ThemeName::Dark => Theme::Dark,
    };
    // Resolving the Layout is the expensive part (about 7.5 ms at 5,000
    // Tables): once per call, and callers ask once per frame at most.
    let resolved = s.layout();
    let listing = s.project().list(None);
    let names: HashMap<&str, &str> = listing
        .groups
        .iter()
        .map(|g| (g.id.as_str(), g.display_name.as_str()))
        .chain(
            listing
                .objects
                .iter()
                .map(|o| (o.id.as_str(), o.display_name.as_str())),
        )
        .collect();
    let mut table_counts: HashMap<&str, u32> = HashMap::new();
    for n in resolved.nodes.values() {
        if n.kind != NodeKind::Object(ObjectKind::Table) {
            continue;
        }
        let mut up = n.parent.as_deref();
        while let Some(g) = up {
            *table_counts.entry(g).or_default() += 1;
            up = resolved.nodes.get(g).and_then(|p| p.parent.as_deref());
        }
    }
    let nodes = resolved
        .nodes
        .values()
        .filter(|n| n.visible)
        .map(|n| {
            let is_group = n.kind == NodeKind::Group;
            SceneNode {
                id: n.id.clone(),
                kind: match n.kind {
                    NodeKind::Group => "group",
                    NodeKind::Object(k) => k.as_str(),
                }
                .into(),
                parent: n.parent.clone(),
                label: names.get(n.id.as_str()).unwrap_or(&n.id.as_str()).to_string(),
                x: n.rect.x as f64,
                y: n.rect.y as f64,
                w: n.rect.w as f64,
                h: n.rect.h as f64,
                collapsed: n.collapsed,
                table_count: is_group.then(|| table_counts.get(n.id.as_str()).copied().unwrap_or(0)),
                fill: n.resolved_color.map(|c| core_theme.fill(c).to_hex()),
            }
        })
        .collect();
    Scene {
        layout: resolved.layout.clone(),
        nodes,
        label_color: core_theme.label().to_hex(),
    }
}

impl AppCore {
    /// The Layout drawn for `theme`.
    pub fn scene(&self, theme: ThemeName) -> Result<Scene, CommandError> {
        self.with(|s| scene(s, theme))
    }

    pub fn new() -> AppCore {
        AppCore {
            session: Mutex::new(None),
        }
    }

    fn lock(&self) -> MutexGuard<'_, Option<Session>> {
        self.session.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Run `f` on the open Session.
    fn with<T>(&self, f: impl FnOnce(&mut Session) -> T) -> Result<T, CommandError> {
        match self.lock().as_mut() {
            Some(s) => Ok(f(s)),
            None => Err(error(NO_PROJECT, "no Project is open")),
        }
    }

    /// Open the Project at `path` (its folder or manifest), replacing any
    /// open one.
    pub fn open_project(&self, path: &Path) -> Result<ProjectSummary, CommandError> {
        let mut session = Session::open(path).map_err(|diags| CommandError {
            diagnostics: diags.iter().map(dto).collect(),
        })?;
        // The core picks the manifest's default Layout, else one named
        // `default`. A Project with other Layouts only still shows one
        // rather than falling back to automatic placement.
        if session.active_layout().is_none() {
            if let Some(first) = session.layout_names().first().cloned() {
                session.set_active_layout(Some(&first));
            }
        }
        let out = summary(&session);
        *self.lock() = Some(session);
        Ok(out)
    }

    pub fn summary(&self) -> Result<ProjectSummary, CommandError> {
        self.with(|s| summary(s))
    }
}

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Mutex, MutexGuard};

use kpdb_core::color::Theme;
use kpdb_core::command::{MoveNode, Rejected, SaveError, Session, SetCollapsed};
use kpdb_core::layout::NodeKind;
use kpdb_core::model::ObjectKind;
use kpdb_core::Diagnostic;

use crate::dto::*;

/// No Project is open.
pub const NO_PROJECT: &str = "KP1500";
/// A command names an Object that does not exist.
pub const NOT_FOUND: &str = "KP1501";
/// Saving was refused: files changed on disk since they were loaded.
pub const SAVE_CONFLICT: &str = "KP1502";

/// The one Project the app holds, behind a lock so commands run one at a
/// time (the core is synchronous; see the spec's architecture section).
pub struct AppCore {
    session: Mutex<Option<Session>>,
    revision: AtomicU32,
    /// Terminal tabs, app settings and the file watcher: see `app_terminal.rs`.
    pub(crate) extras: crate::app_terminal::Extras,
    /// The running arrangement, if any: see `arrange_ui.rs`.
    pub(crate) arrange: crate::arrange_ui::ArrangeState,
    /// Import, sync, connections and restore points: see `plan_ui.rs`.
    pub(crate) plans: crate::plan_ui::PlanHost,
    /// The scene the frontend was last sent, for delta scenes: see `scene_delta.rs`.
    pub(crate) sent_scene: Mutex<Option<crate::scene_delta::SentScene>>,
    pub(crate) scene_serial: AtomicU32,
}

impl Default for AppCore {
    fn default() -> Self {
        Self::new()
    }
}

pub(crate) fn error(code: &str, message: &str) -> CommandError {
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

/// A refused save as a command error: `KP1502` when files changed on disk.
pub(crate) fn save_error(e: SaveError) -> CommandError {
    match e {
        SaveError::ChangedOnDisk(files) => error(
            SAVE_CONFLICT,
            &format!("changed on disk since it was loaded: {}", files.join(", ")),
        ),
        SaveError::Io(d) => CommandError {
            diagnostics: vec![dto(&d)],
        },
    }
}

pub(crate) fn dto(d: &Diagnostic) -> DiagnosticDto {
    DiagnosticDto {
        severity: d.severity.as_str().into(),
        code: d.code.into(),
        message: d.message.clone(),
        file: d.file.clone(),
        line: d.line,
        id_path: d.id_path.clone(),
    }
}

pub(crate) fn status(s: &Session) -> Status {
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
        // the manifest's own name, else the folder's
        name: s
            .project()
            .manifest
            .name
            .clone()
            .filter(|n| !n.trim().is_empty())
            .unwrap_or_else(|| {
                dir.file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default()
            }),
        groups: group_tree(&listing, None),
        objects,
        layout: s.active_layout().map(String::from),
        layouts: s.layout_names(),
        status: status(s),
    }
}

pub(crate) fn scene(s: &Session, theme: ThemeName) -> Scene {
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
    let stats = crate::canvas::group_stats(&resolved, &names);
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
                label: names
                    .get(n.id.as_str())
                    .unwrap_or(&n.id.as_str())
                    .to_string(),
                x: n.rect.x as f64,
                y: n.rect.y as f64,
                w: n.rect.w as f64,
                h: n.rect.h as f64,
                anchor_x: n.abs_x as f64,
                anchor_y: n.abs_y as f64,
                rel_x: n.x as f64,
                rel_y: n.y as f64,
                collapsed: n.collapsed,
                table_count: is_group
                    .then(|| table_counts.get(n.id.as_str()).copied().unwrap_or(0)),
                group_count: is_group.then(|| stats.get(n.id.as_str()).map_or(0, |g| g.groups)),
                object_count: is_group.then(|| stats.get(n.id.as_str()).map_or(0, |g| g.objects)),
                preview: stats
                    .get(n.id.as_str())
                    .filter(|_| n.collapsed)
                    .map(|g| g.preview.clone())
                    .unwrap_or_default(),
                fill: n.resolved_color.map(|c| core_theme.fill(c).to_hex()),
                // set by hand, else black or white for the best contrast
                // with the fill
                text_color: n
                    .text_color
                    .as_deref()
                    .and_then(|c| kpdb_core::color::parse(c).ok())
                    .or_else(|| {
                        n.resolved_color
                            .map(|c| kpdb_core::color::best_text(core_theme.fill(c)))
                    })
                    .map(|l| l.to_hex()),
                text_manual: n
                    .text_color
                    .as_deref()
                    .is_some_and(|c| kpdb_core::color::parse(c).is_ok())
                    .then_some(true),
            }
        })
        .collect();
    Scene {
        layout: resolved.layout.clone(),
        nodes,
        label_color: core_theme.label().to_hex(),
        hidden: crate::canvas::hidden_items(&resolved, &names),
        links: crate::canvas::links(s.project(), &resolved),
    }
}

fn details(s: &Session, id: &str) -> Option<ObjectDetails> {
    use kpdb_core::view::{Head, Shown};
    let header = |h: &Head, field_count: Option<u32>| ObjectHeader {
        id: h.id.clone(),
        kind: h.kind.into(),
        group: h.group.clone(),
        db_name: h.db_name.clone(),
        display_name: h.display_name.clone(),
        field_count,
    };
    Some(match s.project().show(id)? {
        Shown::Table(t) => {
            let head = Head {
                kind: t.kind,
                id: t.id.clone(),
                group: t.group.clone(),
                group_path: t.group_path.clone(),
                db_name: t.db_name.clone(),
                display_name: t.display_name.clone(),
                comment: t.comment.clone(),
            };
            ObjectDetails {
                header: header(&head, Some(t.fields.len() as u32)),
                comment: t.comment,
                fields: t
                    .fields
                    .iter()
                    .map(|f| FieldRow {
                        id: f.id.clone(),
                        type_label: f.type_label(),
                        nullable: f.nullable,
                        identity: f.identity,
                        primary_key: t.primary_key.contains(&f.id),
                    })
                    .collect(),
            }
        }
        Shown::View(v) => plain(header(&v.head, None), v.head.comment),
        Shown::Procedure(v) => plain(header(&v.head, None), v.head.comment),
        Shown::Trigger(v) => plain(header(&v.head, None), v.head.comment),
        Shown::Sequence(v) => plain(header(&v.head, None), v.head.comment),
        Shown::Enum(v) => plain(header(&v.head, None), v.head.comment),
        // Groups and Fields are not Objects; the canvas does not ask.
        Shown::Group(_) | Shown::Field(_) => return None,
    })
}

fn plain(header: ObjectHeader, comment: Option<String>) -> ObjectDetails {
    ObjectDetails {
        header,
        comment,
        fields: Vec::new(),
    }
}

impl AppCore {
    /// An Object's details, read when asked for.
    pub fn object_details(&self, id: &str) -> Result<ObjectDetails, CommandError> {
        self.with(|s| details(s, id))?
            .ok_or_else(|| error(NOT_FOUND, &format!("no Object `{id}`")))
    }

    /// Write the open Project, as it is now (unsaved edits included), to
    /// `path` as DBML.
    pub fn export_dbml(&self, path: &Path) -> Result<(), CommandError> {
        let text = self.with(|s| kpdb_core::export::dbml::export(s.project()))?;
        std::fs::write(path, text).map_err(|e| {
            error(
                kpdb_core::diagnostic::code::EXPORT_IO,
                &format!("cannot write {}: {e}", path.display()),
            )
        })
    }

    /// The Layout drawn for `theme`.
    pub fn scene(&self, theme: ThemeName) -> Result<Scene, CommandError> {
        self.with(|s| scene(s, theme))
    }

    pub fn new() -> AppCore {
        Self::with_dirs(
            crate::settings::Settings::open_default(),
            crate::recovery::default_dir(),
        )
    }

    /// An AppCore whose app settings live in `settings` (tests use a temp
    /// file); recovery snapshots go to a `recovery` folder beside it.
    pub fn with_settings(settings: crate::settings::Settings) -> AppCore {
        let dir = settings.path().parent().map(|p| p.join("recovery"));
        Self::with_dirs(settings, dir.unwrap_or_else(crate::recovery::default_dir))
    }

    /// An AppCore with its settings and its recovery snapshot folder given.
    pub fn with_dirs(
        settings: crate::settings::Settings,
        recovery_dir: std::path::PathBuf,
    ) -> AppCore {
        AppCore {
            session: Mutex::new(None),
            revision: AtomicU32::new(0),
            extras: crate::app_terminal::Extras::new(settings, recovery_dir),
            arrange: Default::default(),
            plans: crate::plan_ui::PlanHost::new(),
            sent_scene: Mutex::new(None),
            scene_serial: AtomicU32::new(0),
        }
    }

    pub(crate) fn lock(&self) -> MutexGuard<'_, Option<Session>> {
        self.session.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Run `f` on the open Session.
    pub(crate) fn with<T>(&self, f: impl FnOnce(&mut Session) -> T) -> Result<T, CommandError> {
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
        self.forget_sent_scene();
        Ok(out)
    }

    /// Create a Project in `dir` (made when missing; refused when it already
    /// holds one) and open it. The name defaults to the folder's name. A
    /// refusal leaves any open Project open.
    pub fn new_project(
        &self,
        dir: &Path,
        name: Option<&str>,
    ) -> Result<ProjectSummary, CommandError> {
        let name = name
            .map(str::to_owned)
            .or_else(|| dir.file_name().map(|n| n.to_string_lossy().into_owned()));
        kpdb_core::lifecycle::init(
            dir,
            &kpdb_core::lifecycle::InitOptions {
                name,
                dialects: Vec::new(),
            },
        )
        .map_err(|d| CommandError {
            diagnostics: vec![dto(&d)],
        })?;
        self.open_project(dir)
    }

    /// The skills folder "Save agent skill to Project..." starts the folder
    /// picker at, and uses when none is chosen.
    pub fn skill_default_destination(&self) -> Result<String, CommandError> {
        let dir = self.project_dir()?;
        Ok(kpdb_core::skill::default_destination(&dir)
            .display()
            .to_string())
    }

    /// Save the Agent skill for the open Project into `destination` (a
    /// skills folder; default: the repository's). An edited copy is refused
    /// with the message `kpdb skill install` gives.
    pub fn save_skill(&self, destination: Option<&Path>) -> Result<SkillSaved, CommandError> {
        let dir = self.project_dir()?;
        let opts = kpdb_core::skill::InstallOptions {
            destination: destination.map(Path::to_path_buf),
            force: false,
        };
        let report = kpdb_core::skill::install(&dir, &opts).map_err(|d| CommandError {
            diagnostics: vec![dto(&d)],
        })?;
        if let Some(message) = report.refused_message() {
            return Err(error(kpdb_core::skill::codes::REFUSED, &message));
        }
        Ok(SkillSaved {
            skill_dir: report.skill_dir.display().to_string(),
            files: report
                .files
                .iter()
                .map(|f| SkillFileSaved {
                    path: f.path.display().to_string(),
                    outcome: f.outcome.as_str().into(),
                })
                .collect(),
            instruction_block: report.instruction_block,
        })
    }

    fn project_dir(&self) -> Result<PathBuf, CommandError> {
        self.with(|s| PathBuf::from(&summary(s).path))
    }

    /// The Layout that edits go to: the active one, else a new `default`.
    pub(crate) fn edit_layout(s: &mut Session) -> String {
        match s.active_layout() {
            Some(l) => l.to_string(),
            None => {
                s.set_active_layout(Some("default"));
                "default".into()
            }
        }
    }

    pub(crate) fn event(&self, s: &Session, changed_ids: Vec<String>, reset: bool) -> ChangeEvent {
        ChangeEvent {
            revision: self.revision.fetch_add(1, Ordering::SeqCst) + 1,
            changed_ids,
            reset,
            status: status(s),
        }
    }

    pub(crate) fn rejected(r: Rejected) -> CommandError {
        CommandError {
            diagnostics: r.diagnostics.iter().map(dto).collect(),
        }
    }

    /// Move a Table, view, Group... to `x`, `y` relative to its parent Group
    /// (ADR 0006). While dragging, pass `drag = true`: the moves of one drag
    /// then make a single undo step; the next non-drag command ends it.
    pub fn move_node(
        &self,
        id: &str,
        x: i64,
        y: i64,
        drag: bool,
    ) -> Result<ChangeEvent, CommandError> {
        self.with(|s| {
            let layout = Self::edit_layout(s);
            let cmd = MoveNode::new(&layout, id, x, y);
            let applied = if drag {
                s.apply_coalescing(&cmd, &cmd.coalescing_key())
            } else {
                s.apply(&cmd)
            }
            .map_err(Self::rejected)?;
            Ok(self.event(s, applied.changed_ids, false))
        })?
    }

    pub fn set_collapsed(&self, id: &str, collapsed: bool) -> Result<ChangeEvent, CommandError> {
        self.with(|s| {
            let layout = Self::edit_layout(s);
            let applied = s
                .apply(&SetCollapsed::new(&layout, &[id], collapsed))
                .map_err(Self::rejected)?;
            Ok(self.event(s, applied.changed_ids, false))
        })?
    }

    pub fn undo(&self) -> Result<ChangeEvent, CommandError> {
        self.with(|s| {
            s.undo().map_err(Self::rejected)?;
            Ok(self.event(s, Vec::new(), true))
        })?
    }

    pub fn redo(&self) -> Result<ChangeEvent, CommandError> {
        self.with(|s| {
            s.redo().map_err(Self::rejected)?;
            Ok(self.event(s, Vec::new(), true))
        })?
    }

    /// Write the changed files. Refuses when a file changed on disk since it
    /// was loaded.
    pub fn save(&self) -> Result<ChangeEvent, CommandError> {
        self.with(|s| {
            s.save().map_err(save_error)?;
            Ok(self.event(s, Vec::new(), false))
        })?
    }

    /// How the Project is stored: `single` (one manifest file) or `split`
    /// (a directory per Group).
    pub fn storage(&self) -> Result<String, CommandError> {
        self.with(|s| {
            if kpdb_core::split::is_split(s.dir()) {
                "split"
            } else {
                "single"
            }
            .to_string()
        })
    }

    /// Convert the Project to `single` or `split` storage. Unsaved edits are
    /// saved first (the conversion works on the files); the Project is then
    /// re-read, which clears the undo history.
    pub fn set_storage(&self, to: &str) -> Result<ChangeEvent, CommandError> {
        let target = match to {
            "single" => kpdb_core::convert::Storage::Single,
            "split" => kpdb_core::convert::Storage::Split,
            _ => return Err(error(NOT_FOUND, "storage is `single` or `split`")),
        };
        self.with(|s| {
            if kpdb_core::split::is_split(s.dir()) == (target == kpdb_core::convert::Storage::Split)
            {
                return Err(error(
                    NOT_FOUND,
                    &format!("the Project already uses {to} storage"),
                ));
            }
            s.save().map_err(save_error)?;
            let dir = s.dir().to_path_buf();
            kpdb_core::convert::convert(&dir, target).map_err(|e| {
                use kpdb_core::convert::ConvertError as E;
                match e {
                    E::Invalid(d) => CommandError {
                        diagnostics: d.iter().map(dto).collect(),
                    },
                    E::Refused(m) | E::Io(m) => error(NOT_FOUND, &m),
                }
            })?;
            s.reload().map_err(|d| CommandError {
                diagnostics: d.iter().map(dto).collect(),
            })?;
            Ok(self.event(s, Vec::new(), true))
        })?
    }

    /// Re-read every file, discarding unsaved edits and the undo history.
    pub fn reload(&self) -> Result<ChangeEvent, CommandError> {
        self.with(|s| {
            s.reload().map_err(|d| CommandError {
                diagnostics: d.iter().map(dto).collect(),
            })?;
            Ok(self.event(s, Vec::new(), true))
        })?
    }

    /// Every current Diagnostic of the Project, including problems with the
    /// active Layout file (which the model's own Diagnostics do not cover).
    pub fn diagnostics(&self) -> Result<Vec<DiagnosticDto>, CommandError> {
        self.with(|s| {
            let mut out: Vec<DiagnosticDto> = s.diagnostics().iter().map(dto).collect();
            out.extend(s.layout().diagnostics.iter().map(dto));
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
            for d in &mut out {
                name_the_element(s.project(), &names, d);
            }
            out
        })
    }

    pub fn summary(&self) -> Result<ProjectSummary, CommandError> {
        self.with(|s| summary(s))
    }
}

/// Add the display name of the element a Diagnostic is about to its message,
/// so it can be told apart on the canvas, where only display names show.
/// `id_path` is `object` (or Group) or `table.field`; nothing is added when
/// the display name is the Id or nothing is known.
fn name_the_element(
    project: &kpdb_core::project::Project,
    names: &HashMap<&str, &str>,
    d: &mut DiagnosticDto,
) {
    let Some(path) = d.id_path.as_deref() else {
        return;
    };
    let mut parts = path.split('.');
    let Some(first) = parts.next() else { return };
    let Some(&owner) = names.get(first) else {
        return;
    };
    let mut label = owner.to_string();
    if let Some(field) = parts.next() {
        // only a Field has a display name; a constraint (foreign key, unique,
        // index) is named by its Id in the message, so only its Table is added
        let shown = project
            .manifest
            .tables
            .get(first)
            .and_then(|t| t.fields.get(field))
            .map(|f| f.display_name.as_deref().unwrap_or(field));
        if let Some(shown) = shown {
            label = format!("{label} \u{203a} {shown}");
        }
    }
    if label != path && !d.message.contains(&label) {
        d.message = format!("{} (display name: {label})", d.message);
    }
}

//! Auto-arrange in the app (#50). See `lib.rs` for the IPC summary.
//!
//! [`AppCore::arrange`] is one blocking call meant for a worker thread (the
//! shell's commands are `async`, so they already are): it builds an
//! [`ArrangePlan`] under the Session lock (a plan owns a copy of what it
//! needs), releases the lock while the arrangement runs, then re-takes it to
//! apply the result as one undo step, but only when nothing the plan was
//! built from has changed meanwhile.

use std::sync::atomic::{AtomicBool, Ordering};

use serde::Serialize;
use ts_rs::TS;

use kpdb_core::auto_arrange::{ArrangePlan, Options};
use kpdb_core::Diagnostic;

use crate::dto::*;
use crate::AppCore;

/// What to arrange.
#[derive(Debug, Clone, serde::Deserialize, Serialize, TS)]
pub struct ArrangeRequest {
    /// Arrange only this Group's subtree; `None` is the whole Project.
    pub group: Option<String>,
    /// Place only what has no position yet, leave the rest where it is.
    pub keep_existing: bool,
}

/// Event `arrange-progress`: how far the arrangement is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
pub struct ArrangeProgress {
    pub groups_done: u32,
    pub groups_total: u32,
}

/// How an arrangement ended.
#[derive(Debug, Clone, Serialize, TS)]
pub struct ArrangeOutcome {
    /// `applied`, `cancelled`, or `stale` (the Project changed while it ran
    /// and the result was thrown away).
    pub status: String,
    /// Entries written (0 unless applied).
    pub entries: u32,
    /// The change, when applied.
    pub event: Option<ChangeEvent>,
    /// A sentence for the user when nothing was applied.
    pub notice: Option<String>,
    /// Subtree mode, applied: sibling Groups (same parent) whose boxes the
    /// arranged Group's new box overlaps. The Group keeps its top-left
    /// corner but may have grown (#49). Empty otherwise.
    pub overlaps: Vec<String>,
    /// Subtree mode, applied: the arranged Group's parent Group, which the
    /// user can arrange instead to make room. `None` for a top-level Group.
    pub parent: Option<String>,
}

fn diag(d: &Diagnostic) -> crate::dto::CommandError {
    crate::dto::CommandError {
        diagnostics: vec![crate::core::dto(d)],
    }
}

/// A hash of every file's text in the Session: changes exactly when
/// structure, membership or any Layout changed (an undo that returns to the
/// same text does not count, and a save does not either). Hashing a
/// 5,000-Table Project takes a few milliseconds.
fn fingerprint(s: &kpdb_core::command::Session) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for f in s.files() {
        f.hash(&mut h);
        s.file_text(&f).hash(&mut h);
    }
    s.active_layout().hash(&mut h);
    h.finish()
}

/// Another arrangement is already running.
pub const ARRANGE_BUSY: &str = "KP1690";
/// The result was discarded because the Project changed (see the notice).
pub const ARRANGE_STALE: &str = "KP1691";

/// Whether an arrangement runs, and the request to stop it.
#[derive(Default)]
pub(crate) struct ArrangeState {
    running: AtomicBool,
    cancel: AtomicBool,
}

/// Clears `running` however the run ends.
struct Running<'a>(&'a ArrangeState);

impl Drop for Running<'_> {
    fn drop(&mut self) {
        self.0.running.store(false, Ordering::SeqCst);
    }
}

fn cancelled() -> ArrangeOutcome {
    notice_outcome(
        "cancelled",
        "Arranging was cancelled; nothing changed.".into(),
    )
}

fn notice_outcome(status: &str, notice: String) -> ArrangeOutcome {
    ArrangeOutcome {
        status: status.into(),
        entries: 0,
        event: None,
        notice: Some(notice),
        overlaps: Vec::new(),
        parent: None,
    }
}

impl AppCore {
    /// Ask the running arrangement to stop; it ends as `cancelled` and
    /// changes nothing. Harmless when none runs.
    pub fn cancel_arrange(&self) {
        if self.arrange.running.load(Ordering::SeqCst) {
            self.arrange.cancel.store(true, Ordering::SeqCst);
        }
    }

    /// Arrange the Project or a Group's subtree. Blocks until done.
    /// `on_progress` is called from this thread while the lock is free.
    pub fn arrange(
        &self,
        req: &ArrangeRequest,
        on_progress: &dyn Fn(ArrangeProgress),
    ) -> Result<ArrangeOutcome, CommandError> {
        if self.arrange.running.swap(true, Ordering::SeqCst) {
            return Err(crate::core::error(
                ARRANGE_BUSY,
                "an arrangement is already running",
            ));
        }
        let _running = Running(&self.arrange);
        self.arrange.cancel.store(false, Ordering::SeqCst);
        let (print, plan) = self
            .with(|s| {
                let layout = Self::edit_layout(s);
                let resolved = s.resolve_layout(Some(&layout));
                ArrangePlan::new(
                    s.project(),
                    &resolved,
                    &layout,
                    req.group.as_deref(),
                    req.keep_existing,
                )
                .map(|p| (fingerprint(s), p))
            })?
            .map_err(|d| diag(&d))?;
        let mut report = |p: kpdb_core::auto_arrange::Progress| {
            on_progress(ArrangeProgress {
                groups_done: p.groups_done as u32,
                groups_total: p.groups_total as u32,
            })
        };
        let cancel = || self.arrange.cancel.load(Ordering::SeqCst);
        let mut opts = Options {
            cancel: Some(&cancel),
            progress: Some(&mut report),
            ..Options::default()
        };
        let cmd = match plan.run(&mut opts) {
            Ok(c) if !cancel() => c,
            Ok(_) => return Ok(cancelled()),
            Err(d) if d.code == kpdb_core::auto_arrange::codes::CANCELLED => return Ok(cancelled()),
            Err(d) => return Err(diag(&d)),
        };
        let entries = cmd.entries.len() as u32;
        self.with(|s| {
            if fingerprint(s) != print {
                return Ok(notice_outcome(
                    "stale",
                    format!(
                        "The Project changed while arranging, so the result was discarded \
                         ({ARRANGE_STALE}). Run the arrangement again to use the current state."
                    ),
                ));
            }
            let applied = s.apply(&cmd).map_err(Self::rejected)?;
            let (overlaps, parent) = match &req.group {
                Some(g) => group_overlaps(s, g),
                None => (Vec::new(), None),
            };
            Ok(ArrangeOutcome {
                status: "applied".into(),
                entries,
                event: Some(self.event(s, applied.changed_ids, false)),
                notice: None,
                overlaps,
                parent,
            })
        })?
    }
}

/// Sibling Groups whose drawn box intersects Group `id`'s, and its parent.
fn group_overlaps(s: &kpdb_core::command::Session, id: &str) -> (Vec<String>, Option<String>) {
    let resolved = s.layout();
    let Some(g) = resolved.nodes.get(id) else {
        return (Vec::new(), None);
    };
    let a = g.rect;
    let overlaps = resolved
        .nodes
        .values()
        .filter(|n| {
            n.id != g.id
                && n.visible
                && n.parent == g.parent
                && n.kind == kpdb_core::layout::NodeKind::Group
        })
        .filter(|n| {
            let b = n.rect;
            a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h
        })
        .map(|n| n.id.clone())
        .collect();
    (overlaps, g.parent.clone())
}

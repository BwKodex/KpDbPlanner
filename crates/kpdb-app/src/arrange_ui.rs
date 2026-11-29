//! Auto-arrange in the app (#50). See `lib.rs` for the IPC summary.
//!
//! [`AppCore::arrange`] is one blocking call meant for a worker thread (the
//! shell's commands are `async`, so they already are): it builds an
//! [`ArrangePlan`] under the Session lock (a plan owns a copy of what it
//! needs), releases the lock while the arrangement runs, then re-takes it to
//! apply the result as one undo step, but only when nothing the plan was
//! built from has changed meanwhile.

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

impl AppCore {
    /// Arrange the Project or a Group's subtree. Blocks until done.
    /// `on_progress` is called from this thread while the lock is free.
    pub fn arrange(
        &self,
        req: &ArrangeRequest,
        on_progress: &dyn Fn(ArrangeProgress),
    ) -> Result<ArrangeOutcome, CommandError> {
        let (print, plan) = self.with(|s| {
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
        let mut opts = Options::default();
        opts.progress = Some(&mut report);
        let cmd = plan.run(&mut opts).map_err(|d| diag(&d))?;
        let entries = cmd.entries.len() as u32;
        self.with(|s| {
            if fingerprint(s) != print {
                return Ok(ArrangeOutcome {
                    status: "stale".into(),
                    entries: 0,
                    event: None,
                    notice: Some(
                        "The Project changed while arranging, so the result was discarded \
                         (KP1691). Run the arrangement again to use the current state."
                            .into(),
                    ),
                });
            }
            let applied = s.apply(&cmd).map_err(Self::rejected)?;
            Ok(ArrangeOutcome {
                status: "applied".into(),
                entries,
                event: Some(self.event(s, applied.changed_ids, false)),
                notice: None,
            })
        })?
    }
}

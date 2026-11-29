//! Delta scenes (ADR 0010). A drag changes one Table (and perhaps the
//! derived size of the Groups around it), but `scene` rebuilds and ships
//! all 5,450 nodes. `scene_update` remembers the scene it last sent and,
//! when the frontend says it holds that one, sends only the nodes that
//! differ. The diff is exact (it compares the new scene with the one sent),
//! not guessed from the change event's `changed_ids`, so a Group whose size
//! or colour followed a Table's move is included for free.
//!
//! Anything that is not a plain per-node change (nodes appeared or
//! disappeared because a Group was collapsed or hidden, another theme, a
//! different Layout, new links) falls back to a full scene.

use std::sync::atomic::Ordering;

use crate::canvas_dto::SceneUpdate;
use crate::dto::{CommandError, Scene, SceneNode, ThemeName};
use crate::AppCore;

/// The scene most recently sent to the frontend.
pub(crate) struct SentScene {
    serial: u32,
    theme: ThemeName,
    scene: Scene,
}

/// The nodes of `new` that differ from `old`, when `new` is `old` with some
/// nodes changed in place: same Layout name, label colour, hidden list,
/// links, and the same node Ids in the same order. `None` otherwise.
pub(crate) fn changed_nodes(old: &Scene, new: &Scene) -> Option<Vec<SceneNode>> {
    if old.layout != new.layout
        || old.label_color != new.label_color
        || old.hidden != new.hidden
        || old.links != new.links
        || old.nodes.len() != new.nodes.len()
    {
        return None;
    }
    let mut changed = Vec::new();
    for (a, b) in old.nodes.iter().zip(&new.nodes) {
        if a.id != b.id {
            return None;
        }
        if a != b {
            changed.push(b.clone());
        }
    }
    Some(changed)
}

impl AppCore {
    /// Forget what was sent (a Project was opened): the next update is full.
    pub(crate) fn forget_sent_scene(&self) {
        *self.sent_scene.lock().unwrap_or_else(|p| p.into_inner()) = None;
    }

    /// The scene for `theme` as an update to the one the frontend holds:
    /// `have` is the serial of that scene (`None`: it holds nothing, or
    /// wants to start over, as after a `reset` change event). A delta is sent
    /// only when `have` is the scene sent last; every update, delta or full,
    /// replaces what is remembered as sent.
    pub fn scene_update(
        &self,
        theme: ThemeName,
        have: Option<u32>,
    ) -> Result<SceneUpdate, CommandError> {
        // build under the Session lock, then release it before comparing
        let scene = self.scene(theme)?;
        let mut sent = self.sent_scene.lock().unwrap_or_else(|p| p.into_inner());
        let serial = self.scene_serial.fetch_add(1, Ordering::SeqCst) + 1;
        let delta = match (sent.as_ref(), have) {
            (Some(s), Some(h)) if s.serial == h && s.theme == theme => {
                changed_nodes(&s.scene, &scene).map(|nodes| (h, nodes))
            }
            _ => None,
        };
        Ok(match delta {
            Some((base, nodes)) => {
                *sent = Some(SentScene {
                    serial,
                    theme,
                    scene,
                });
                SceneUpdate::Delta {
                    base,
                    serial,
                    nodes,
                }
            }
            None => {
                *sent = Some(SentScene {
                    serial,
                    theme,
                    scene: scene.clone(),
                });
                SceneUpdate::Full { serial, scene }
            }
        })
    }
}

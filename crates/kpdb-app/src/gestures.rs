//! The command layer behind the canvas editing gestures (#35): moving
//! several nodes at once, dropping Tables into Groups, creating on the
//! canvas, collapsing many Groups and the impact of a bulk delete. (Bulk
//! property edits, moves and deletes are `EditRequest` variants.) Every
//! gesture is one undo step, and a refused one changes nothing.

use kpdb_core::command::{
    AddGroup, AddPlaced, AddTable, Batch, Command, MoveNode, MoveObject, SetCollapsed,
};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::core::error;
use crate::dto::{ChangeEvent, CommandError};
use crate::dto_edit::{Impact, ReferenceDto};
use crate::AppCore;

/// A gesture names no Objects (an empty selection).
pub const EMPTY_SELECTION: &str = "KP1670";
/// A drop target is not a Group.
pub const NOT_A_GROUP: &str = "KP1671";

/// One node of a multi-move: its position relative to its parent Group.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct NodeMove {
    pub id: String,
    pub x: f64,
    pub y: f64,
}

/// `(file name, TypeScript source)` for the types here.
pub fn gesture_typescript_files() -> Vec<(String, String)> {
    let cfg = ts_rs::Config::new();
    vec![(
        format!("{}.ts", <NodeMove as TS>::name(&cfg)),
        <NodeMove as TS>::export_to_string(&cfg).expect("exportable"),
    )]
}

fn empty() -> CommandError {
    error(EMPTY_SELECTION, "nothing is selected")
}

/// The key that makes the moves of one drag (of one or many nodes), and the
/// drop that ends it, a single undo step.
fn drag_key(moves: &[NodeMove]) -> String {
    match moves {
        [one] => format!("move/{}", one.id),
        many => format!(
            "move-many/{}",
            many.iter()
                .map(|m| m.id.as_str())
                .collect::<Vec<_>>()
                .join(",")
        ),
    }
}

fn move_commands(layout: &str, moves: &[NodeMove]) -> Vec<Box<dyn Command>> {
    moves
        .iter()
        .map(|m| {
            Box::new(MoveNode::new(
                layout,
                &m.id,
                m.x.round() as i64,
                m.y.round() as i64,
            )) as Box<dyn Command>
        })
        .collect()
}

impl AppCore {
    /// Move several nodes (a multi-select drag), positions relative to their
    /// parent Groups. With `drag`, the moves of one drag are a single undo
    /// step (end it with `end_drag`).
    pub fn move_nodes(&self, moves: &[NodeMove], drag: bool) -> Result<ChangeEvent, CommandError> {
        if moves.is_empty() {
            return Err(empty());
        }
        self.with(|s| {
            let layout = Self::edit_layout(s);
            let batch = Batch {
                commands: move_commands(&layout, moves),
            };
            let applied = if drag {
                s.apply_coalescing(&batch, &drag_key(moves))
            } else {
                s.apply(&batch)
            }
            .map_err(Self::rejected)?;
            Ok(self.event(s, applied.changed_ids, false))
        })?
    }

    /// Finish a drag by dropping `moves` (their final positions) into the
    /// Group `to` (`None`: the Project root). The Objects keep the position
    /// they were dropped at on screen. The drop joins the drag's undo step.
    pub fn drop_into_group(
        &self,
        moves: &[NodeMove],
        to: Option<&str>,
    ) -> Result<ChangeEvent, CommandError> {
        if moves.is_empty() {
            return Err(empty());
        }
        self.with(|s| {
            if let Some(g) = to {
                if !s.project().list(None).groups.iter().any(|x| x.id == g) {
                    return Err(error(NOT_A_GROUP, &format!("`{g}` is not a Group")));
                }
            }
            let layout = Self::edit_layout(s);
            let mut commands = move_commands(&layout, moves);
            for m in moves {
                commands.push(Box::new(MoveObject {
                    id: m.id.clone(),
                    to: to.map(String::from),
                }));
            }
            let applied = s
                .apply_coalescing(&Batch { commands }, &drag_key(moves))
                .map_err(Self::rejected)?;
            Ok(self.event(s, applied.changed_ids, false))
        })?
    }

    /// Create a Table in `group` at `x`, `y` (relative to the Group).
    pub fn add_table_at(
        &self,
        group: Option<&str>,
        x: i64,
        y: i64,
    ) -> Result<ChangeEvent, CommandError> {
        self.with(|s| {
            let layout = Self::edit_layout(s);
            let cmd = AddPlaced::new(
                Box::new(AddTable {
                    group: group.map(String::from),
                    ..Default::default()
                }),
                &layout,
                group,
                x,
                y,
            );
            let applied = s.apply(&cmd).map_err(Self::rejected)?;
            Ok(self.event(s, applied.changed_ids, false))
        })?
    }

    /// Create a Group in `parent` at `x`, `y` (relative to the parent). With no
    /// `id`, a free one is picked.
    pub fn add_group_at(
        &self,
        id: Option<&str>,
        parent: Option<&str>,
        x: i64,
        y: i64,
    ) -> Result<ChangeEvent, CommandError> {
        self.with(|s| {
            let layout = Self::edit_layout(s);
            let id = id
                .map(String::from)
                .unwrap_or_else(|| Self::free_group_id(s));
            let cmd = AddPlaced::new(
                Box::new(AddGroup {
                    id,
                    parent: parent.map(String::from),
                    display_name: None,
                    comment: None,
                    color: None,
                }),
                &layout,
                parent,
                x,
                y,
            );
            let applied = s.apply(&cmd).map_err(Self::rejected)?;
            Ok(self.event(s, applied.changed_ids, false))
        })?
    }

    /// Collapse or expand several Groups and Tables as one step.
    pub fn set_collapsed_many(
        &self,
        ids: &[String],
        collapsed: bool,
    ) -> Result<ChangeEvent, CommandError> {
        if ids.is_empty() {
            return Err(empty());
        }
        self.with(|s| {
            let layout = Self::edit_layout(s);
            let ids: Vec<&str> = ids.iter().map(String::as_str).collect();
            let applied = s
                .apply(&SetCollapsed::new(&layout, &ids, collapsed))
                .map_err(Self::rejected)?;
            Ok(self.event(s, applied.changed_ids, false))
        })?
    }

    /// What deleting all of `ids` (Objects) would break. References between
    /// the Objects being deleted do not count.
    pub fn impact_many(&self, ids: &[String]) -> Result<Impact, CommandError> {
        if ids.is_empty() {
            return Err(empty());
        }
        self.with(|s| {
            let mut references: Vec<ReferenceDto> = Vec::new();
            for id in ids {
                for r in s.impact(id) {
                    if ids.contains(&r.owner) {
                        continue;
                    }
                    let dto = ReferenceDto {
                        kind: crate::edit::reference_kind(r.kind).into(),
                        from: r.from,
                        owner: r.owner,
                        removable: r.removable,
                    };
                    let seen = references
                        .iter()
                        .any(|x| x.kind == dto.kind && x.from == dto.from && x.owner == dto.owner);
                    if !seen {
                        references.push(dto);
                    }
                }
            }
            Impact {
                id: ids.join(", "),
                references,
                contained_objects: 0,
            }
        })
    }
}

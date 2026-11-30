// Dragging Tables and Group headers. A drag is the node's position relative
// to its parent Group plus the pointer movement, snapped to the grid (the
// core snaps too: this keeps the preview and the stored value identical).
import type { Point } from "../viewport";

/** The Layout grid, the same value as `kpdb_core::layout::GRID`. */
export const GRID = 8;

export function snap(v: number): number {
  const s = Math.round(v / GRID) * GRID;
  return s === 0 ? 0 : s; // no -0
}

export interface DragInput {
  /** The node's position relative to its parent when the drag began. */
  rel: Point;
  /** Pointer positions in screen px: where the drag began and now. */
  from: Point;
  to: Point;
  /** Screen px per world unit. */
  scale: number;
}

/** The relative position `move_node` should be sent for the pointer's current spot. */
export function dragPosition({ rel, from, to, scale }: DragInput): Point {
  return {
    x: snap(rel.x + (to.x - from.x) / scale),
    y: snap(rel.y + (to.y - from.y) / scale),
  };
}

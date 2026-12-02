// Pure geometry of the editing gestures: which Group a drop lands in, what a
// marquee selects, which Field row a point is over. World coordinates (the
// scene's x, y, w, h), never screen px.
import type { Scene } from "../../generated/Scene";
import type { SceneNode } from "../../generated/SceneNode";
import type { Point } from "../../viewport";

/** Layout constants shared with `draw.ts` and `kpdb_core::layout`. */
export const HEADER_H = 32;
export const ROW_H = 24;

function byId(scene: Scene): Map<string, SceneNode> {
  return new Map(scene.nodes.map((n) => [n.id, n]));
}

function hasAncestor(nodes: Map<string, SceneNode>, n: SceneNode, ids: Set<string>): boolean {
  for (let p = n.parent; p !== null; p = nodes.get(p)?.parent ?? null) if (ids.has(p)) return true;
  return false;
}

function depth(nodes: Map<string, SceneNode>, n: SceneNode): number {
  let d = 0;
  for (let p = n.parent; p !== null; p = nodes.get(p)?.parent ?? null) d++;
  return d;
}

const contains = (n: SceneNode, p: Point) => p.x >= n.x && p.x <= n.x + n.w && p.y >= n.y && p.y <= n.y + n.h;

/**
 * The innermost Group under `at`, or `null` for the Project root. Groups in
 * `moving` and Groups inside them are not offered: a Table cannot be dropped
 * into what it is being dragged with.
 */
export function deepestGroupAt(scene: Scene, at: Point, moving: Set<string>): string | null {
  const nodes = byId(scene);
  let best: SceneNode | null = null;
  let bestDepth = -1;
  for (const n of scene.nodes) {
    if (n.kind !== "group" || !contains(n, at)) continue;
    if (moving.has(n.id) || hasAncestor(nodes, n, moving)) continue;
    const d = depth(nodes, n);
    if (d > bestDepth) {
      best = n;
      bestDepth = d;
    }
  }
  return best?.id ?? null;
}

/**
 * Where Tables dropped at `at` end up: a Group Id, `null` for the Project
 * root, or `undefined` when nothing should change (every one is already
 * there).
 *
 * `scene` must be the scene as it was when the drag began. A Group's frame is
 * derived from what it holds, so while a Table is dragged out of its Group the
 * frame would follow it and always contain the pointer; the frozen frames are
 * what the user was aiming at.
 *
 * Dropping on empty space only leaves the Group when it is clearly outside:
 * within `margin` (world units) of the Group a Table came from, it stays and
 * the Group grows around it, so nudging a Table past its Group's edge while
 * arranging does not throw it out.
 */
export function dropTarget(
  scene: Scene,
  at: Point,
  moving: Set<string>,
  parents: (string | null)[],
  margin: number,
): string | null | undefined {
  const over = deepestGroupAt(scene, at, moving);
  if (over !== null) return parents.every((p) => p === over) ? undefined : over;
  if (parents.every((p) => p === null)) return undefined;
  const nodes = byId(scene);
  for (const p of parents) {
    const g = p === null ? undefined : nodes.get(p);
    if (g && contains({ ...g, x: g.x - margin, y: g.y - margin, w: g.w + 2 * margin, h: g.h + 2 * margin }, at)) {
      return undefined;
    }
  }
  return null;
}

/** `ids` without the nodes whose Group is in `ids` too (the Group moves them). */
export function topLevelIds(scene: Scene, ids: string[]): string[] {
  const nodes = byId(scene);
  const set = new Set(ids);
  return ids.filter((id) => {
    const n = nodes.get(id);
    return n && !hasAncestor(nodes, n, set);
  });
}

/** What a marquee from `a` to `b` selects: Objects it touches, Groups it fully encloses. */
export function marqueeIds(scene: Scene, a: Point, b: Point): string[] {
  const x0 = Math.min(a.x, b.x);
  const x1 = Math.max(a.x, b.x);
  const y0 = Math.min(a.y, b.y);
  const y1 = Math.max(a.y, b.y);
  return scene.nodes
    .filter((n) =>
      n.kind === "group"
        ? n.x >= x0 && n.y >= y0 && n.x + n.w <= x1 && n.y + n.h <= y1
        : n.x < x1 && n.x + n.w > x0 && n.y < y1 && n.y + n.h > y0,
    )
    .map((n) => n.id);
}

/** The Field row a world `y` is over on Table `t` (`null`: header or past the last row). */
export function fieldRowAt(t: SceneNode, y: number, rowCount: number): number | null {
  const row = Math.floor((y - t.y - HEADER_H) / ROW_H);
  return row >= 0 && row < rowCount ? row : null;
}

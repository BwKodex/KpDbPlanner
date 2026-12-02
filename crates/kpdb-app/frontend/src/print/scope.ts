// What a printout covers: the whole Project or one Group's subtree. Pure: a
// narrower copy of the scene, its extent, and counts for the dialog.
import type { Scene } from "../generated/Scene";
import type { Rect } from "./tiling";
import { boxOf } from "../canvas/routing";

/** World units of white space around the printed diagram. */
export const PAD = 24;

export interface PrintScope {
  /** The scene restricted to the scope; what is drawn on the pages. */
  scene: Scene;
  /** The extent to tile, padded. */
  bounds: Rect;
  /** Tables inside (other Objects are drawn but not counted). */
  tables: number;
}

/** `groupId` null = the whole Project. A Group that is not in the scene
 *  (hidden, deleted) gives an empty scope. */
export function scopeScene(scene: Scene, groupId: string | null): PrintScope {
  let nodes = scene.nodes;
  if (groupId !== null) {
    // the scene lists parents before children, so one pass finds the subtree
    const inside = new Set<string>();
    nodes = nodes.filter((n) => {
      if (n.id === groupId || (n.parent !== null && inside.has(n.parent))) {
        inside.add(n.id);
        return true;
      }
      return false;
    });
  }
  const ids = new Set(nodes.map((n) => n.id));
  const links = scene.links.filter((l) => ids.has(boxOf(l, "from")) && ids.has(boxOf(l, "to")));
  let x0 = Infinity;
  let y0 = Infinity;
  let x1 = -Infinity;
  let y1 = -Infinity;
  let tables = 0;
  for (const n of nodes) {
    x0 = Math.min(x0, n.x);
    y0 = Math.min(y0, n.y);
    x1 = Math.max(x1, n.x + n.w);
    y1 = Math.max(y1, n.y + n.h);
    if (n.kind === "table") tables++;
  }
  const bounds: Rect = nodes.length
    ? { x: x0 - PAD, y: y0 - PAD, w: x1 - x0 + 2 * PAD, h: y1 - y0 + 2 * PAD }
    : { x: 0, y: 0, w: 2 * PAD, h: 2 * PAD };
  return { scene: { ...scene, nodes, links }, bounds, tables };
}

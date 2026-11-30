// The link tooltip, as pure functions: which link is under the pointer, and
// what to say about it. The view owns the DOM; the explanation itself comes
// from the core (`link_details`), because the frontend holds no model.
import type { LinkDetails } from "../generated/LinkDetails";
import type { Scene } from "../generated/Scene";
import type { SceneLink } from "../generated/SceneLink";
import type { SceneNode } from "../generated/SceneNode";
import type { Point } from "../viewport";

const byIdCache = new WeakMap<Scene, Map<string, SceneNode>>();
function nodesById(scene: Scene): Map<string, SceneNode> {
  let m = byIdCache.get(scene);
  if (!m) {
    m = new Map(scene.nodes.map((n) => [n.id, n]));
    byIdCache.set(scene, m);
  }
  return m;
}

function distanceToSegment(p: Point, a: Point, b: Point): number {
  const dx = b.x - a.x;
  const dy = b.y - a.y;
  const len2 = dx * dx + dy * dy;
  const t = len2 === 0 ? 0 : Math.max(0, Math.min(1, ((p.x - a.x) * dx + (p.y - a.y) * dy) / len2));
  return Math.hypot(p.x - (a.x + t * dx), p.y - (a.y + t * dy));
}

/**
 * The link whose line passes within `tolerance` (world units) of `p`, the
 * nearest one if several do. Lines run from centre to centre, as drawn.
 */
export function nearestLink(scene: Scene, p: Point, tolerance: number): SceneLink | null {
  const nodes = nodesById(scene);
  let best: SceneLink | null = null;
  let bestD = tolerance;
  for (const l of scene.links) {
    const a = nodes.get(l.from);
    const b = nodes.get(l.to);
    if (!a || !b) continue;
    const d = distanceToSegment(p, { x: a.x + a.w / 2, y: a.y + a.h / 2 }, { x: b.x + b.w / 2, y: b.y + b.h / 2 });
    if (d <= bestD) {
      best = l;
      bestD = d;
    }
  }
  return best;
}

export interface LinkText {
  title: string;
  lines: string[];
}

const withColumns = (label: string, columns: string[]) => (columns.length > 0 ? `${label} (${columns.join(", ")})` : label);

/** The tooltip's words for a link. */
export function describeLink(d: LinkDetails): LinkText {
  if (d.kind === "fk") {
    const lines = [
      `Child: ${withColumns(d.from.label, d.from.columns)}`,
      `Parent: ${withColumns(d.to.label, d.to.columns)}`,
    ];
    if (d.relationship) {
      const cardinality = d.relationship === "one-to-one" ? "One parent, at most one child" : "One parent, many children";
      const need = d.optional === null ? "" : d.optional ? " · child may have no parent" : " · child requires a parent";
      lines.push(cardinality + need);
    }
    if (d.on_delete) lines.push(`On delete: ${d.on_delete}`);
    if (d.on_update) lines.push(`On update: ${d.on_update}`);
    return { title: `Foreign key ${d.name ?? ""}`.trim(), lines };
  }
  if (d.kind === "view") {
    return { title: "View dependency", lines: [`View: ${d.from.label}`, `Reads from: ${d.to.label}`] };
  }
  return {
    title: `Trigger ${d.name ?? ""}`.trim(),
    lines: [`Trigger: ${d.from.label}`, `Fires on: ${d.to.label}`],
  };
}

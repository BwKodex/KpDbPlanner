// Draws a Scene as SVG markup. Pure: the Scene comes from the core and is
// thrown away on every change event. Semantic zoom here is minimal (Table
// names hide when unreadable, Group titles grow); fields and links come with
// later tickets.
import type { Scene } from "./generated/Scene";
import type { SceneNode } from "./generated/SceneNode";
import type { Bounds } from "./viewport";

/** Below this zoom a Table name is too small to read. */
export const TABLE_LABEL_MIN_ZOOM = 0.3;

const ESCAPES: Record<string, string> = { "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" };
const esc = (s: string) => s.replace(/[&<>"]/g, (c) => ESCAPES[c]);

export function sceneBounds(scene: Scene): Bounds | null {
  if (scene.nodes.length === 0) return null;
  let x0 = Infinity,
    y0 = Infinity,
    x1 = -Infinity,
    y1 = -Infinity;
  for (const n of scene.nodes) {
    x0 = Math.min(x0, n.x);
    y0 = Math.min(y0, n.y);
    x1 = Math.max(x1, n.x + n.w);
    y1 = Math.max(y1, n.y + n.h);
  }
  return { x: x0, y: y0, w: x1 - x0, h: y1 - y0 };
}

function renderNode(n: SceneNode, scene: Scene, selected: boolean, scale: number, changed: boolean): string {
  const isGroup = n.kind === "group";
  const cls = `node ${isGroup ? "group" : "table"}${selected ? " selected" : ""}${changed ? " changed-ext" : ""}`;
  const fill = n.fill ? ` fill="${esc(n.fill)}"` : "";
  let out = `<g class="${cls}" data-id="${esc(n.id)}" data-kind="${esc(n.kind)}"><rect x="${n.x}" y="${n.y}" width="${n.w}" height="${n.h}" rx="4"${fill}/>`;
  if (isGroup) {
    // keep the title readable (about 14 px on screen) as the user zooms out
    const size = Math.min(Math.max(14, 14 / scale), Math.max(14, n.h / 3));
    const count = n.table_count !== null ? `  ${n.table_count}` : "";
    out += `<text x="${n.x + 8}" y="${n.y + size + 4}" font-size="${size}" fill="${esc(scene.label_color)}">${esc(n.label)}<tspan class="badge" font-size="${size * 0.8}">${count}</tspan></text>`;
  } else if (scale >= TABLE_LABEL_MIN_ZOOM) {
    out += `<text x="${n.x + 8}" y="${n.y + 17}" font-size="13">${esc(n.label)}</text>`;
  }
  return out + "</g>";
}

/** `highlight`: Ids of Objects changed externally, drawn with `changed-ext` for a moment. */
export function renderScene(
  scene: Scene,
  selectedId: string | null,
  scale: number,
  highlight?: ReadonlySet<string>,
): string {
  return scene.nodes.map((n) => renderNode(n, scene, n.id === selectedId, scale, highlight?.has(n.id) ?? false)).join("");
}

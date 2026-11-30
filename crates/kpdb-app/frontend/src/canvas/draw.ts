// Draws one frame of the canvas as SVG markup: viewport culling (nothing off
// screen is emitted) plus level of detail (semantic zoom, see lod.ts). Pure:
// the scene and the Field rows come from the core and are thrown away on
// every change event; nothing here is a model. The cost of a frame is
// proportional to what is on screen, not to the size of the Project.
import type { FieldRow } from "../generated/FieldRow";
import type { Scene } from "../generated/Scene";
import type { SceneNode } from "../generated/SceneNode";
import type { Viewport } from "../viewport";
import { detailLevel, linksVisible, MIN_BOX_PX, TILE_DETAIL_MIN_ZOOM, type DetailLevel } from "./lod";
import { titlePlacement } from "./title";

export interface FrameInput {
  scene: Scene;
  viewport: Viewport;
  /** The canvas size in screen px. */
  size: { w: number; h: number };
  selectedId: string | null;
  /** Every selected node (multi-select); `selectedId` alone when absent. */
  selectedIds?: ReadonlySet<string>;
  /** Field rows loaded so far, by Table Id (a cache of core data). */
  fields: Map<string, FieldRow[]>;
  /** Also draw this many screen px beyond the canvas edge (default 0). */
  margin?: number;
  /** Objects changed externally (#32): drawn with `changed-ext` for a moment. */
  highlight?: ReadonlySet<string>;
}

export interface Frame {
  html: string;
  /** Nodes drawn (links not counted). */
  drawn: number;
  links: number;
  level: DetailLevel;
  /** Tables in view that need their Field rows fetched (Fields level only). */
  needFields: string[];
}

/** Layout constants shared with `kpdb_core::layout` (derived sizes). */
const HEADER_H = 32;
const ROW_H = 24;
/** A sub-Group this wide on screen (px) makes its parent a "container". */
const CONTAINER_CHILD_PX = 24;
const MAX_LINKS = 2500;
const MAX_FIELD_REQUESTS = 200;

const ESCAPES: Record<string, string> = { "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" };
const esc = (s: string) => s.replace(/[&<>"]/g, (c) => ESCAPES[c]);
const trunc = (s: string, n: number) => (s.length > n ? s.slice(0, n - 1) + "…" : s);
const num = (n: number) => String(Math.round(n * 100) / 100);

/** `decimal(precision=12, scale=2)` -> `decimal(12,2)`: option names do not fit on a Table. */
export function compactType(label: string): string {
  const m = /^([^(]+)\((.*)\)$/.exec(label);
  if (!m) return label;
  const opts = m[2].split(", ").map((o) => {
    const [k, v] = o.split("=");
    return v === undefined ? k : v === "true" ? k : v === "false" ? `!${k}` : v;
  });
  return `${m[1]}(${opts.join(",")})`;
}

/** What is derived from a scene once: lookups the frame would otherwise rebuild. */
interface SceneIndex {
  byId: Map<string, SceneNode>;
  groups: SceneNode[];
  objects: SceneNode[];
  childGroups: Map<string, SceneNode[]>;
}
const indexes = new WeakMap<Scene, SceneIndex>();

function indexOf(scene: Scene): SceneIndex {
  let ix = indexes.get(scene);
  if (ix) return ix;
  ix = { byId: new Map(), groups: [], objects: [], childGroups: new Map() };
  for (const n of scene.nodes) {
    ix.byId.set(n.id, n);
    if (n.kind === "group") {
      ix.groups.push(n);
      if (n.parent !== null) {
        const l = ix.childGroups.get(n.parent);
        if (l) l.push(n);
        else ix.childGroups.set(n.parent, [n]);
      }
    } else ix.objects.push(n);
  }
  indexes.set(scene, ix);
  return ix;
}

export function drawFrame(input: FrameInput): Frame {
  const { scene, viewport: v, size, selectedId, fields } = input;
  const ix = indexOf(scene);
  const scale = v.scale;
  const level = detailLevel(scale);
  const m = (input.margin ?? 0) / scale;
  const x0 = -v.tx / scale - m;
  const y0 = -v.ty / scale - m;
  const x1 = x0 + size.w / scale + 2 * m;
  const y1 = y0 + size.h / scale + 2 * m;
  const inView = (n: SceneNode) => n.x < x1 && n.x + n.w > x0 && n.y < y1 && n.y + n.h > y0;
  const out: string[] = [];
  const needFields: string[] = [];
  let drawn = 0;
  let linkCount = 0;

  for (const g of ix.groups) {
    if (g.w * scale < MIN_BOX_PX || !inView(g)) continue;
    drawn++;
    out.push(drawGroup(g, scene, scale, g.id === selectedId || !!input.selectedIds?.has(g.id), ix));
  }

  if (linksVisible(scale)) {
    for (const l of scene.links) {
      if (linkCount >= MAX_LINKS) break;
      const a = ix.byId.get(l.from);
      const b = ix.byId.get(l.to);
      if (!a || !b || !(inView(a) || inView(b))) continue;
      linkCount++;
      out.push(
        `<line class="link ${esc(l.kind)}" x1="${num(a.x + a.w / 2)}" y1="${num(a.y + a.h / 2)}" x2="${num(b.x + b.w / 2)}" y2="${num(b.y + b.h / 2)}"/>`,
      );
    }
  }

  if (level !== "groups") {
    for (const t of ix.objects) {
      if (t.w * scale < MIN_BOX_PX || !inView(t)) continue;
      drawn++;
      const rows = level === "fields" && t.kind === "table" ? fields.get(t.id) : undefined;
      if (level === "fields" && t.kind === "table" && !rows && needFields.length < MAX_FIELD_REQUESTS) {
        needFields.push(t.id);
      }
      out.push(drawObject(t, scene, level, t.id === selectedId || !!input.selectedIds?.has(t.id), rows, input.highlight?.has(t.id) ?? false));
    }
  }
  return { html: out.join(""), drawn, links: linkCount, level, needFields };
}

function drawGroup(g: SceneNode, scene: Scene, scale: number, selected: boolean, ix: SceneIndex): string {
  const cls = `node group${g.collapsed ? " collapsed" : ""}${selected ? " selected" : ""}`;
  const fill = g.fill ? ` fill="${esc(g.fill)}"` : "";
  const label = esc(scene.label_color);
  let out = `<g class="${cls}" data-id="${esc(g.id)}" data-kind="group"><rect class="body" x="${num(g.x)}" y="${num(g.y)}" width="${num(g.w)}" height="${num(g.h)}" rx="${g.collapsed ? 8 : 4}"${fill}/>`;
  const badge = g.table_count !== null ? String(g.table_count) : "";
  const container =
    !g.collapsed && (ix.childGroups.get(g.id) ?? []).some((c) => c.w * scale >= CONTAINER_CHILD_PX);
  const p = titlePlacement({
    rect: g,
    scale,
    text: g.label + (badge ? "  " + badge : ""),
    container,
  });
  // the grab area for moving the whole Group: a header strip that stays
  // clickable zoomed out, plus the title text itself
  const hdr = Math.min(Math.max(HEADER_H, 14 / scale), g.h / 2);
  if (!g.collapsed) {
    out += `<rect class="hdr" data-part="header" x="${num(g.x)}" y="${num(g.y)}" width="${num(g.w)}" height="${num(hdr)}"/>`;
  }
  out += `<text class="title" data-part="header" x="${num(p.x)}" y="${num(p.y)}" font-size="${num(p.size)}" fill="${label}">${esc(g.label)}${
    badge ? `<tspan class="badge" dx="${num(p.size * 0.4)}" font-size="${num(p.size * 0.8)}">${badge}</tspan>` : ""
  }</text>`;
  if (g.collapsed && scale >= TILE_DETAIL_MIN_ZOOM) {
    const lines = [
      `${g.table_count ?? 0} tables${g.group_count ? ` · ${g.group_count} groups` : ""}`,
      ...g.preview.map((s) => trunc(s, 26)),
    ];
    lines.forEach((s, i) => {
      out += `<text class="tile-line${i === 0 ? " counts" : ""}" x="${num(g.x + 10)}" y="${num(g.y + 40 + i * 12)}" font-size="10" fill="${label}">${esc(s)}</text>`;
    });
  }
  return out + "</g>";
}

function drawObject(
  t: SceneNode,
  scene: Scene,
  level: DetailLevel,
  selected: boolean,
  rows: FieldRow[] | undefined,
  changed = false,
): string {
  const cls = `node table${t.kind === "table" ? "" : " " + esc(t.kind)}${selected ? " selected" : ""}${changed ? " changed-ext" : ""}`;
  const fill = t.fill ? ` fill="${esc(t.fill)}"` : "";
  if (level === "boxes") {
    // thousands of these are on screen at once: a bare rect, no wrapper
    return `<rect class="${cls}" data-id="${esc(t.id)}" x="${num(t.x)}" y="${num(t.y)}" width="${num(t.w)}" height="${num(t.h)}"${fill}/>`;
  }
  const ink = t.fill ? ` fill="${esc(scene.label_color)}"` : "";
  const hh = Math.min(HEADER_H, t.h);
  // The header is a band in the border colour (CSS), rounded at the top to
  // follow the outline; Field rows are striped, with no lines between them.
  let out = `<g class="${cls}" data-id="${esc(t.id)}" data-kind="${esc(t.kind)}"><rect class="box" x="${num(t.x)}" y="${num(t.y)}" width="${num(t.w)}" height="${num(t.h)}" rx="4"${fill}/>`;
  if (rows) {
    rows.forEach((_, i) => {
      if (i % 2 === 1 && HEADER_H + (i + 1) * ROW_H <= t.h) {
        out += `<rect class="stripe" x="${num(t.x)}" y="${num(t.y + HEADER_H + i * ROW_H)}" width="${num(t.w)}" height="${ROW_H}"/>`;
      }
    });
  }
  out += `<path class="thead" d="M${num(t.x)} ${num(t.y + hh)}V${num(t.y + 4)}Q${num(t.x)} ${num(t.y)} ${num(t.x + 4)} ${num(t.y)}H${num(t.x + t.w - 4)}Q${num(t.x + t.w)} ${num(t.y)} ${num(t.x + t.w)} ${num(t.y + 4)}V${num(t.y + hh)}Z"/>`;
  out += `<text class="name" x="${num(t.x + 8)}" y="${num(t.y + 21)}" font-size="13"${ink}>${esc(trunc(t.label, 24))}</text>`;
  if (rows) {
    rows.forEach((f, i) => {
      if (HEADER_H + (i + 1) * ROW_H > t.h) return; // collapsed to its header
      const y = t.y + HEADER_H + i * ROW_H + 16;
      // a transparent row: the grab area for dragging a Field to another Table (foreign key)
      out += `<rect class="frow" data-field="${esc(f.id)}" x="${num(t.x)}" y="${num(y - 16)}" width="${num(t.w)}" height="${ROW_H}" fill="transparent"/>`;
      out += `<text class="field${f.primary_key ? " pk" : ""}" data-field="${esc(f.id)}" x="${num(t.x + 8)}" y="${num(y)}" font-size="11"${ink}>${f.primary_key ? "● " : ""}${esc(trunc(f.id, 16))}</text><text class="ftype" data-field="${esc(f.id)}" x="${num(t.x + t.w - 8)}" y="${num(y)}" font-size="10" text-anchor="end"${ink}>${esc(trunc(compactType(f.type_label), 16))}${f.nullable ? "?" : ""}</text>`;
    });
  }
  return out + "</g>";
}

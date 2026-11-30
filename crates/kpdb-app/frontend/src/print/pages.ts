// Draws the pages of a print job as markup: a numbered overview, then one
// page per tile, each a complete `<section class="print-page">` holding one
// SVG sized in paper px. The diagram itself is `drawFrame` from the canvas
// with a fixed viewport, so print and screen cannot drift apart; this file
// adds the paper furniture (header, footer, alignment marks, overlap bands).
import { drawFrame } from "../canvas/draw";
import type { FieldRow } from "../generated/FieldRow";
import type { TableFields } from "../generated/TableFields";
import type { PrintPlan, PrintOptions } from "./plan";
import type { PrintScope } from "./scope";
import { MARGIN, type NumberedTile, type Rect } from "./tiling";

export interface PrintPage {
  kind: "overview" | "tile";
  /** The tile's page number; null for the overview. */
  page: number | null;
  html: string;
}

/** Fetches Field rows for Tables (the `table_fields` command). */
export type FieldSource = (ids: string[]) => Promise<TableFields[]>;

const ESCAPES: Record<string, string> = { "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" };
const esc = (s: string) => s.replace(/[&<>"]/g, (c) => ESCAPES[c]);
const num = (n: number) => String(Math.round(n * 100) / 100);

/** Marks, header and footer text, px (14 px = 10.5 pt). */
const FURNITURE_PX = 14;
const MARK = 10;

/** Draw one frame, fetching Field rows until none are missing. */
async function frame(
  scope: PrintScope,
  scale: number,
  tx: number,
  ty: number,
  size: { w: number; h: number },
  fields: Map<string, FieldRow[]>,
  source: FieldSource,
): Promise<string> {
  for (let guard = 0; ; guard++) {
    const f = drawFrame({
      scene: scope.scene,
      viewport: { scale, tx, ty },
      size,
      selectedId: null,
      fields,
    });
    if (f.needFields.length === 0 || guard > 1000) return f.html;
    const got = await source(f.needFields);
    for (const t of got) fields.set(t.id, t.fields);
    // an Id the core no longer knows would be asked for forever
    for (const id of f.needFields) if (!fields.has(id)) fields.set(id, []);
  }
}

interface Ctx {
  scope: PrintScope;
  plan: PrintPlan;
  opts: PrintOptions;
  title: string;
  fields: Map<string, FieldRow[]>;
  source: FieldSource;
}

function shell(c: Ctx, kind: string, body: string, footer: string): string {
  const { page, content } = c.plan.layout;
  const head = `${esc(c.title)}`;
  const right = `scale ${Math.round(c.opts.scale * 100)}% · ${c.opts.paper} ${c.opts.orientation}`;
  return (
    `<section class="print-page" data-print-theme="${c.opts.theme}" data-kind="${kind}" style="width:${page.w}px;height:${page.h}px">` +
    `<svg xmlns="http://www.w3.org/2000/svg" width="${page.w}" height="${page.h}" viewBox="0 0 ${page.w} ${page.h}">` +
    `<rect class="paper" width="${page.w}" height="${page.h}"/>` +
    `<text class="p-head" x="${MARGIN}" y="${MARGIN - 12}" font-size="${FURNITURE_PX}">${head}</text>` +
    `<text class="p-head dim" x="${content.x + content.w}" y="${MARGIN - 12}" font-size="${FURNITURE_PX}" text-anchor="end">${esc(right)}</text>` +
    body +
    footer +
    `</svg></section>`
  );
}

function footerText(c: Ctx, content: string): string {
  const f = c.plan.layout.footer;
  return `<line class="p-rule" x1="${f.x}" y1="${f.y + 4}" x2="${f.x + f.w}" y2="${f.y + 4}"/>${content}`.replace(
    "@Y",
    num(f.y + 4 + FURNITURE_PX + 4),
  );
}

function regMark(x: number, y: number): string {
  return (
    `<g class="reg-mark"><line x1="${num(x - MARK)}" y1="${num(y)}" x2="${num(x + MARK)}" y2="${num(y)}"/>` +
    `<line x1="${num(x)}" y1="${num(y - MARK)}" x2="${num(x)}" y2="${num(y + MARK)}"/></g>`
  );
}

async function overview(c: Ctx): Promise<PrintPage> {
  const { content } = c.plan.layout;
  const { grid, numbering } = c.plan;
  const last = grid.tiles[grid.tiles.length - 1];
  const first = grid.tiles[0];
  const ext: Rect = { x: first.x, y: first.y, w: last.x + last.w - first.x, h: last.y + last.h - first.y };
  const s = Math.min(content.w / ext.w, content.h / ext.h);
  const tx = content.x + (content.w - ext.w * s) / 2 - ext.x * s;
  const ty = content.y + (content.h - ext.h * s) / 2 - ext.y * s;
  const inner = await frame(c.scope, s, tx - content.x, ty - content.y, content, c.fields, c.source);
  let map = "";
  const pageOf = new Map(numbering.pages.map((p) => [p.row * grid.cols + p.col, p]));
  grid.tiles.forEach((t, i) => {
    const x = tx + t.x * s;
    const y = ty + t.y * s;
    const p = pageOf.get(i);
    if (!p) {
      map += `<rect class="map-blank" x="${num(x)}" y="${num(y)}" width="${num(t.w * s)}" height="${num(t.h * s)}"/>`;
      return;
    }
    const size = Math.max(14, Math.min(t.w * s, t.h * s) * 0.34);
    map +=
      `<rect class="map-cell" x="${num(x)}" y="${num(y)}" width="${num(t.w * s)}" height="${num(t.h * s)}"/>` +
      `<text class="map-num" data-map-page="${p.page}" data-row="${p.row + 1}" data-col="${p.col + 1}" x="${num(x + (t.w * s) / 2)}" y="${num(y + (t.h * s) / 2 + size * 0.35)}" font-size="${num(size)}" text-anchor="middle">${p.page}</text>`;
  });
  const body =
    `<svg class="tile" x="${content.x}" y="${content.y}" width="${content.w}" height="${content.h}"><g class="diagram" transform="translate(${num(tx - content.x)} ${num(ty - content.y)}) scale(${num(s)})">${inner}</g></svg>` +
    `<g class="map">${map}</g>`;
  const n = numbering.pages.length;
  const foot = footerText(
    c,
    `<text class="p-foot" data-footer-overview="1" x="${c.plan.layout.footer.x}" y="@Y" font-size="${FURNITURE_PX}">Overview · ${n} page${n === 1 ? "" : "s"} · ${grid.rows} row${grid.rows === 1 ? "" : "s"} × ${grid.cols} column${grid.cols === 1 ? "" : "s"} · assemble by the numbers, matching the overlap marks</text>`,
  );
  return { kind: "overview", page: null, html: shell(c, "overview", body, foot) };
}

async function tilePage(c: Ctx, t: NumberedTile): Promise<PrintPage> {
  const { content } = c.plan.layout;
  const { grid, numbering, overlap } = c.plan;
  const s = c.opts.scale;
  const inner = await frame(c.scope, s, -t.x * s, -t.y * s, content, c.fields, c.source);
  const at = (row: number, col: number) =>
    numbering.pages.find((p) => p.row === row && p.col === col)?.page ?? null;
  const cx = content.x;
  const cy = content.y;
  const cr = content.x + content.w;
  const cb = content.y + content.h;
  let furniture = "";
  // the overlap bands: ground this page shares with a neighbour
  const label = (txt: string, x: number, y: number, rotate: boolean) =>
    `<text class="edge-label" x="${num(x)}" y="${num(y)}" font-size="${FURNITURE_PX}" text-anchor="middle"${rotate ? ` transform="rotate(-90 ${num(x)} ${num(y)})"` : ""}>${txt}</text>`;
  const right = t.col < grid.cols - 1 ? at(t.row, t.col + 1) : null;
  const left = t.col > 0 ? at(t.row, t.col - 1) : null;
  const below = t.row < grid.rows - 1 ? at(t.row + 1, t.col) : null;
  const above = t.row > 0 ? at(t.row - 1, t.col) : null;
  const mid = { x: (cx + cr) / 2, y: (cy + cb) / 2 };
  if (t.col < grid.cols - 1) {
    furniture += `<rect class="band" x="${cr - overlap}" y="${cy}" width="${overlap}" height="${content.h}"/>`;
    if (right) furniture += label(`p. ${right} →`, cr - overlap / 2 + 5, mid.y, true);
  }
  if (t.col > 0) {
    furniture += `<rect class="band" x="${cx}" y="${cy}" width="${overlap}" height="${content.h}"/>`;
    if (left) furniture += label(`← p. ${left}`, cx + overlap / 2 + 5, mid.y, true);
  }
  if (t.row < grid.rows - 1) {
    furniture += `<rect class="band" x="${cx}" y="${cb - overlap}" width="${content.w}" height="${overlap}"/>`;
    if (below) furniture += label(`p. ${below} ↓`, mid.x, cb - overlap / 2 + 5, false);
  }
  if (t.row > 0) {
    furniture += `<rect class="band" x="${cx}" y="${cy}" width="${content.w}" height="${overlap}"/>`;
    if (above) furniture += label(`↑ p. ${above}`, mid.x, cy + overlap / 2 + 5, false);
  }
  const marks = regMark(cx, cy) + regMark(cr, cy) + regMark(cx, cb) + regMark(cr, cb);
  const body =
    `<svg class="tile" x="${cx}" y="${cy}" width="${content.w}" height="${content.h}"><g class="diagram" transform="translate(${num(-t.x * s)} ${num(-t.y * s)}) scale(${num(s)})">${inner}</g></svg>` +
    `<rect class="frame" x="${cx}" y="${cy}" width="${content.w}" height="${content.h}"/>` +
    furniture +
    marks;
  const n = numbering.pages.length;
  const foot = footerText(
    c,
    `<text class="p-foot" data-footer-page="${t.page}" data-row="${t.row + 1}" data-col="${t.col + 1}" x="${c.plan.layout.footer.x}" y="@Y" font-size="${FURNITURE_PX}">Page ${t.page} of ${n} · Row ${t.row + 1} of ${grid.rows} · Column ${t.col + 1} of ${grid.cols}</text>`,
  );
  return { kind: "tile", page: t.page, html: shell(c, "tile", body, foot) };
}

/** All pages, overview first. `onProgress` is called after each page. */
export async function renderPages(
  scope: PrintScope,
  plan: PrintPlan,
  opts: PrintOptions,
  source: FieldSource,
  title: string,
  onProgress?: (done: number, total: number) => void,
  /** Stop after this many sheets (the dialog's preview draws only the first). */
  limit = Infinity,
): Promise<PrintPage[]> {
  const c: Ctx = { scope, plan, opts, title, fields: new Map(), source };
  const pages: PrintPage[] = [await overview(c)];
  onProgress?.(1, plan.pageCount);
  for (const t of plan.numbering.pages) {
    if (pages.length >= limit) break;
    pages.push(await tilePage(c, t));
    onProgress?.(pages.length, plan.pageCount);
  }
  return pages;
}

// Connector routing: orthogonal lines between Table boxes, with rounded
// corners and end marks. Pure geometry (no DOM), in canvas coordinates.
import type { Scene } from "../generated/Scene";
import type { SceneLink } from "../generated/SceneLink";

export type Rect = { x: number; y: number; w: number; h: number };
export type Pt = { x: number; y: number };
export type Side = "l" | "r" | "t" | "b";
export type Route = { points: Pt[]; startDir: Pt; endDir: Pt };

/** How far a line runs straight out of a box before it may bend. */
export const STUB = 20;
/** Clearance kept around a box the line goes past. */
const MARGIN = 14;
const MAX_NEAR = 24;

const DIRS: Record<Side, Pt> = { l: { x: -1, y: 0 }, r: { x: 1, y: 0 }, t: { x: 0, y: -1 }, b: { x: 0, y: 1 } };

export function chooseSides(a: Rect, b: Rect): [Side, Side] {
  const gapX = Math.max(b.x - (a.x + a.w), a.x - (b.x + b.w));
  const gapY = Math.max(b.y - (a.y + a.h), a.y - (b.y + b.h));
  if (gapX >= gapY) {
    return b.x + b.w / 2 >= a.x + a.w / 2 ? ["r", "l"] : ["l", "r"];
  }
  return b.y + b.h / 2 >= a.y + a.h / 2 ? ["b", "t"] : ["t", "b"];
}

export function attachPoint(r: Rect, side: Side, f: number): Pt {
  switch (side) {
    case "l": return { x: r.x, y: r.y + r.h * f };
    case "r": return { x: r.x + r.w, y: r.y + r.h * f };
    case "t": return { x: r.x + r.w * f, y: r.y };
    default: return { x: r.x + r.w * f, y: r.y + r.h };
  }
}

// ---- obstacles -------------------------------------------------------------

const CELL = 256;

export class ObstacleIndex {
  private cells = new Map<string, number[]>();
  constructor(private items: { id: string; rect: Rect }[]) {
    items.forEach((it, i) => {
      for (const key of cellsOf(it.rect.x, it.rect.y, it.rect.x + it.rect.w, it.rect.y + it.rect.h)) {
        const list = this.cells.get(key);
        if (list) list.push(i);
        else this.cells.set(key, [i]);
      }
    });
  }
  /** The items whose box meets `area` (touching edges excluded). */
  query(area: Rect): { id: string; rect: Rect }[] {
    const seen = new Set<number>();
    const out: { id: string; rect: Rect }[] = [];
    for (const key of cellsOf(area.x, area.y, area.x + area.w, area.y + area.h)) {
      for (const i of this.cells.get(key) ?? []) {
        if (seen.has(i)) continue;
        seen.add(i);
        const r = this.items[i].rect;
        if (overlaps(r, area.x, area.y, area.x + area.w, area.y + area.h)) out.push(this.items[i]);
      }
    }
    return out;
  }
  /** How many distinct boxes the polyline passes through. */
  hits(points: Pt[], ignore: Set<string>): number {
    const hit = new Set<number>();
    for (let i = 1; i < points.length; i++) {
      const [x0, x1] = ordered(points[i - 1].x, points[i].x);
      const [y0, y1] = ordered(points[i - 1].y, points[i].y);
      for (const key of cellsOf(x0, y0, x1, y1)) {
        for (const n of this.cells.get(key) ?? []) {
          if (hit.has(n) || ignore.has(this.items[n].id)) continue;
          if (overlaps(this.items[n].rect, x0, y0, x1, y1)) hit.add(n);
        }
      }
    }
    return hit.size;
  }
}

function ordered(a: number, b: number): [number, number] {
  return a <= b ? [a, b] : [b, a];
}
function* cellsOf(x0: number, y0: number, x1: number, y1: number): Generator<string> {
  for (let cx = Math.floor(x0 / CELL); cx <= Math.floor(x1 / CELL); cx++)
    for (let cy = Math.floor(y0 / CELL); cy <= Math.floor(y1 / CELL); cy++) yield `${cx},${cy}`;
}
/** Strict overlap: a line along an edge does not count. */
function overlaps(r: Rect, x0: number, y0: number, x1: number, y1: number): boolean {
  return x1 > r.x && x0 < r.x + r.w && y1 > r.y && y0 < r.y + r.h;
}

// ---- routing ---------------------------------------------------------------

export type RouteOptions = {
  slotA?: number;
  slotB?: number;
  index?: ObstacleIndex;
};

const swap = (p: Pt): Pt => ({ x: p.y, y: p.x });

/** Drop repeated points and the middle point of a straight run. */
function simplify(pts: Pt[]): Pt[] {
  const out: Pt[] = [];
  for (const p of pts) {
    const last = out[out.length - 1];
    if (last && last.x === p.x && last.y === p.y) continue;
    out.push(p);
  }
  for (let i = out.length - 2; i > 0; i--) {
    const a = out[i - 1], b = out[i], c = out[i + 1];
    if ((a.x === b.x && b.x === c.x) || (a.y === b.y && b.y === c.y)) out.splice(i, 1);
  }
  return out;
}

function length(pts: Pt[]): number {
  let n = 0;
  for (let i = 1; i < pts.length; i++) n += Math.abs(pts[i].x - pts[i - 1].x) + Math.abs(pts[i].y - pts[i - 1].y);
  return n;
}

export function routeBetween(a: Rect, b: Rect, o: RouteOptions = {}): Route {
  const [sa, sb] = chooseSides(a, b);
  const p0 = attachPoint(a, sa, o.slotA ?? 0.5);
  const p1 = attachPoint(b, sb, o.slotB ?? 0.5);
  const startDir = DIRS[sa];
  const endDir = DIRS[sb];
  const horizontal = sa === "l" || sa === "r";

  // Work in a frame where the facing axis is x; swap back at the end.
  const f = horizontal ? (p: Pt) => p : swap;
  const q0 = f(p0), q1 = f(p1);
  const d0 = f(startDir).x, d1 = f(endDir).x;

  const own = [a, b];
  const near: Rect[] = [...own];
  if (o.index) {
    const x0 = Math.min(p0.x, p1.x) - 80, y0 = Math.min(p0.y, p1.y) - 80;
    const area = { x: x0, y: y0, w: Math.abs(p0.x - p1.x) + 160, h: Math.abs(p0.y - p1.y) + 160 };
    for (const it of o.index.query(area).slice(0, MAX_NEAR)) near.push(it.rect);
  }
  const alongFacing = (r: Rect): [number, number] => (horizontal ? [r.x, r.x + r.w] : [r.y, r.y + r.h]);
  const alongOther = (r: Rect): [number, number] => (horizontal ? [r.y, r.y + r.h] : [r.x, r.x + r.w]);
  const ys = new Set<number>([q0.y, q1.y, (q0.y + q1.y) / 2]);
  const xs: number[] = [(q0.x + q1.x) / 2];
  for (const r of near) {
    const [lo, hi] = alongOther(r);
    ys.add(lo - MARGIN);
    ys.add(hi + MARGIN);
    const [flo, fhi] = alongFacing(r);
    xs.push(flo - MARGIN, fhi + MARGIN);
  }

  const cands: Pt[][] = [];
  if (q0.y === q1.y && (q1.x - q0.x) * d0 > 0) cands.push([q0, q1]);
  for (const mx of xs) {
    if ((mx - q0.x) * d0 > 0 && (mx - q1.x) * d1 > 0) {
      cands.push([q0, { x: mx, y: q0.y }, { x: mx, y: q1.y }, q1]);
    }
  }
  const s0 = { x: q0.x + d0 * STUB, y: q0.y };
  const s1 = { x: q1.x + d1 * STUB, y: q1.y };
  for (const cy of ys) {
    cands.push([q0, s0, { x: s0.x, y: cy }, { x: s1.x, y: cy }, s1, q1]);
  }

  const none = new Set<string>();
  const ownIndex = new ObstacleIndex(own.map((rect, i) => ({ id: `own${i}`, rect })));
  let best: Pt[] | null = null;
  let bestScore = Infinity;
  for (const c of cands) {
    const pts = simplify(c.map(horizontal ? (p) => p : swap));
    const hits = (o.index ? o.index.hits(pts, none) : 0) + ownIndex.hits(pts, none);
    const score = hits * 10000 + length(pts) + (pts.length - 2) * 30;
    if (score < bestScore) {
      bestScore = score;
      best = pts;
    }
  }
  return { points: best!, startDir, endDir };
}

// ---- drawing ---------------------------------------------------------------

const num = (v: number): string => String(Math.round(v * 100) / 100 + 0);

/** A path through `pts` whose corners are rounded with radius up to `r`. */
export function roundedPath(pts: Pt[], r: number): string {
  let d = `M${num(pts[0].x)} ${num(pts[0].y)}`;
  for (let i = 1; i < pts.length - 1; i++) {
    const p = pts[i], a = pts[i - 1], b = pts[i + 1];
    const inLen = Math.abs(p.x - a.x) + Math.abs(p.y - a.y);
    const outLen = Math.abs(b.x - p.x) + Math.abs(b.y - p.y);
    const rad = Math.min(r, inLen / 2, outLen / 2);
    const ux = Math.sign(p.x - a.x), uy = Math.sign(p.y - a.y);
    const vx = Math.sign(b.x - p.x), vy = Math.sign(b.y - p.y);
    d += `L${num(p.x - ux * rad)} ${num(p.y - uy * rad)}Q${num(p.x)} ${num(p.y)} ${num(p.x + vx * rad)} ${num(p.y + vy * rad)}`;
  }
  const last = pts[pts.length - 1];
  return `${d}L${num(last.x)} ${num(last.y)}`;
}

/**
 * The marks at the two ends of a link, as path data (strokes only). The
 * route runs from the child (the Table holding the foreign key) to the
 * parent: the parent end gets an arrowhead pointing at the Table, the child
 * end a crow's foot (`many`) or a bar (`one`); views and triggers have only
 * the arrowhead, on the Object they depend on.
 */
export function endMarks(route: Route, cardinality: string, size: number): { parent: string; child: string } {
  const w = size * 0.6;
  const end = route.points[route.points.length - 1];
  const e = route.endDir;
  const base = { x: end.x + e.x * size, y: end.y + e.y * size };
  const parent = `M${num(base.x - e.y * w)} ${num(base.y + e.x * w)}L${num(end.x)} ${num(end.y)}L${num(base.x + e.y * w)} ${num(base.y - e.x * w)}`;

  const s = route.points[0];
  const d = route.startDir;
  let child = "";
  if (cardinality === "many") {
    const apex = { x: s.x + d.x * size, y: s.y + d.y * size };
    const a = { x: s.x + d.y * w, y: s.y - d.x * w };
    const b = { x: s.x - d.y * w, y: s.y + d.x * w };
    child = `M${num(a.x)} ${num(a.y)}L${num(apex.x)} ${num(apex.y)}L${num(b.x)} ${num(b.y)}M${num(apex.x)} ${num(apex.y)}L${num(s.x)} ${num(s.y)}`;
  } else if (cardinality === "one") {
    const c = { x: s.x + d.x * size * 0.6, y: s.y + d.y * size * 0.6 };
    child = `M${num(c.x + d.y * w)} ${num(c.y - d.x * w)}L${num(c.x - d.y * w)} ${num(c.y + d.x * w)}`;
  }
  return { parent, child };
}

// ---- a scene's links ---------------------------------------------------------

/** The drawn box a link end sits on: the Object, or the collapsed Group hiding it. */
export function boxOf(link: SceneLink, end: "from" | "to"): string {
  return (end === "from" ? link.from_box : link.to_box) || link[end];
}

type Slots = { a: number; b: number };

/** Routes every link of a scene; spreads links that share a box side. */
export class LinkRouter {
  private rects = new Map<string, Rect>();
  private slots = new Map<SceneLink, Slots>();
  private cache = new Map<SceneLink, Route | null>();
  private index?: ObstacleIndex;

  constructor(private scene: Scene, opts: { avoid?: boolean } = {}) {
    const obstacles: { id: string; rect: Rect }[] = [];
    for (const n of scene.nodes) {
      const rect = { x: n.x, y: n.y, w: n.w, h: n.h };
      this.rects.set(n.id, rect);
      if (n.kind !== "group" || n.collapsed) obstacles.push({ id: n.id, rect });
    }
    if (opts.avoid ?? true) this.index = new ObstacleIndex(obstacles);
    this.assignSlots();
  }

  private assignSlots(): void {
    type End = { link: SceneLink; which: "a" | "b"; order: number; seq: number };
    const groups = new Map<string, End[]>();
    this.scene.links.forEach((link, seq) => {
      const a = this.rects.get(boxOf(link, "from")), b = this.rects.get(boxOf(link, "to"));
      if (!a || !b) return;
      const [sa, sb] = chooseSides(a, b);
      const push = (id: string, side: Side, which: "a" | "b", other: Rect) => {
        const key = `${id}|${side}`;
        const order = side === "l" || side === "r" ? other.y + other.h / 2 : other.x + other.w / 2;
        const list = groups.get(key) ?? [];
        list.push({ link, which, order, seq });
        groups.set(key, list);
      };
      push(boxOf(link, "from"), sa, "a", b);
      push(boxOf(link, "to"), sb, "b", a);
    });
    for (const list of groups.values()) {
      list.sort((x, y) => x.order - y.order || x.seq - y.seq);
      list.forEach((e, i) => {
        const s = this.slots.get(e.link) ?? { a: 0.5, b: 0.5 };
        s[e.which] = (i + 1) / (list.length + 1);
        this.slots.set(e.link, s);
      });
    }
  }

  /** The route of a link, or null if one of its Objects is not drawn. */
  route(link: SceneLink): Route | null {
    if (this.cache.has(link)) return this.cache.get(link)!;
    const a = this.rects.get(boxOf(link, "from")), b = this.rects.get(boxOf(link, "to"));
    const s = this.slots.get(link);
    const r = a && b ? routeBetween(a, b, { slotA: s?.a, slotB: s?.b, index: this.index }) : null;
    this.cache.set(link, r);
    return r;
  }

  /** The route with some boxes elsewhere (during a drag); not cached. */
  routeMoved(link: SceneLink, moved: (id: string) => Rect | undefined): Route | null {
    const ia = boxOf(link, "from"), ib = boxOf(link, "to");
    const a = moved(ia) ?? this.rects.get(ia);
    const b = moved(ib) ?? this.rects.get(ib);
    if (!a || !b) return null;
    const s = this.slots.get(link);
    return routeBetween(a, b, { slotA: s?.a, slotB: s?.b });
  }
}

/** Above this many links the lines are not routed around other tables. */
const AVOID_MAX_LINKS = 1500;
const routers = new WeakMap<Scene, LinkRouter>();

/** The router of a scene, made once and kept as long as the scene lives. */
export function routerFor(scene: Scene): LinkRouter {
  let r = routers.get(scene);
  if (!r) {
    r = new LinkRouter(scene, { avoid: scene.links.length <= AVOID_MAX_LINKS });
    routers.set(scene, r);
  }
  return r;
}

/** Corner radius and end-mark size, in world units. */
// They grow with the zoom, but slower than the canvas itself (square root),
// within limits: not huge when zoomed out, not tiny when zoomed in.
const onScreen = (px: number, scale: number, lo: number, hi: number): number =>
  Math.min(hi, Math.max(lo, px * Math.sqrt(scale))) / scale;
export const cornerRadius = (scale: number): number => onScreen(8, scale, 4, 16);
export const markSize = (scale: number): number => onScreen(11, scale, 6, 22);

/** The SVG for one link: its line and its end marks. */
export function linkSvg(link: SceneLink, route: Route, scale: number, esc: (s: string) => string): string {
  const marks = endMarks(route, link.cardinality, markSize(scale));
  return (
    `<g class="link ${esc(link.kind)}" data-from="${esc(link.from)}" data-to="${esc(link.to)}" data-name="${esc(link.name)}">` +
    `<path class="route" d="${roundedPath(route.points, cornerRadius(scale))}"/>` +
    `<path class="mark" d="${marks.parent}${marks.child}"/></g>`
  );
}

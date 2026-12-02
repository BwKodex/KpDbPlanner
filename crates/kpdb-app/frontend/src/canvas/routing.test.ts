import { describe, expect, it } from "vitest";
import {
  cornerRadius,
  markSize,
  attachPoint,
  chooseSides,
  endMarks,
  LinkRouter,
  ObstacleIndex,
  roundedPath,
  routeBetween,
  STUB,
  type Rect,
} from "./routing";
import type { Scene } from "../generated/Scene";
import type { SceneNode } from "../generated/SceneNode";

const rect = (x: number, y: number, w = 100, h = 60): Rect => ({ x, y, w, h });

/** Every segment of the route is horizontal or vertical. */
const orthogonal = (pts: { x: number; y: number }[]) =>
  pts.every((p, i) => i === 0 || p.x === pts[i - 1].x || p.y === pts[i - 1].y);

describe("chooseSides", () => {
  it("leaves by the side that faces the other table", () => {
    expect(chooseSides(rect(0, 0), rect(300, 0))).toEqual(["r", "l"]);
    expect(chooseSides(rect(300, 0), rect(0, 0))).toEqual(["l", "r"]);
    expect(chooseSides(rect(0, 0), rect(0, 300))).toEqual(["b", "t"]);
    expect(chooseSides(rect(0, 300), rect(0, 0))).toEqual(["t", "b"]);
  });
  it("uses the axis with the bigger gap when the tables are diagonal", () => {
    expect(chooseSides(rect(0, 0), rect(500, 100))).toEqual(["r", "l"]);
    expect(chooseSides(rect(0, 0), rect(150, 500))).toEqual(["b", "t"]);
  });
  it("still picks facing sides when the tables overlap", () => {
    expect(chooseSides(rect(0, 0), rect(60, 20))).toEqual(["r", "l"]);
  });
});

describe("attachPoint", () => {
  it("is on the side, a fraction of the way along it", () => {
    expect(attachPoint(rect(10, 20, 100, 60), "r", 0.5)).toEqual({ x: 110, y: 50 });
    expect(attachPoint(rect(10, 20, 100, 60), "t", 0.25)).toEqual({ x: 35, y: 20 });
    expect(attachPoint(rect(10, 20, 100, 60), "l", 0)).toEqual({ x: 10, y: 20 });
  });
});

describe("routeBetween", () => {
  it("is a straight line between tables that line up", () => {
    const r = routeBetween(rect(0, 0), rect(300, 0));
    expect(r.points).toEqual([
      { x: 100, y: 30 },
      { x: 300, y: 30 },
    ]);
    expect(r.startDir).toEqual({ x: 1, y: 0 });
    expect(r.endDir).toEqual({ x: -1, y: 0 });
  });
  it("bends at right angles, in the gap between the tables, when they do not line up", () => {
    const a = rect(0, 0);
    const b = rect(300, 200);
    const r = routeBetween(a, b);
    expect(orthogonal(r.points)).toBe(true);
    expect(r.points[0]).toEqual({ x: 100, y: 30 }); // leaves a's right side
    expect(r.points.at(-1)).toEqual({ x: 300, y: 230 }); // arrives at b's left side
    // every bend is between the two tables, never over either of them
    for (const p of r.points.slice(1, -1)) expect(p.x).toBeGreaterThanOrEqual(100);
    for (const p of r.points.slice(1, -1)) expect(p.x).toBeLessThanOrEqual(300);
    expect(r.points.length).toBe(4); // a Z: two bends
  });
  it("leaves and arrives straight for at least the stub length before bending", () => {
    const r = routeBetween(rect(0, 0), rect(160, 200));
    const [p0, p1] = r.points;
    expect(Math.abs(p1.x - p0.x) + Math.abs(p1.y - p0.y)).toBeGreaterThanOrEqual(Math.min(STUB, 30));
  });
  it("goes around a table that is in the way, not through it", () => {
    const a = rect(0, 0);
    const b = rect(600, 0);
    const wall = { id: "wall", rect: rect(250, -40, 100, 140) };
    const free = routeBetween(a, b);
    const blocked = routeBetween(a, b, { index: new ObstacleIndex([wall]) });
    expect(index().hits(free.points, new Set())).toBeGreaterThan(0); // the straight line hits it
    expect(new ObstacleIndex([wall]).hits(blocked.points, new Set())).toBe(0);
    expect(orthogonal(blocked.points)).toBe(true);
    function index() {
      return new ObstacleIndex([wall]);
    }
  });
  it("never runs over the tables it joins", () => {
    const a = rect(0, 0);
    const b = rect(20, 150); // below, mostly overlapping in x
    const r = routeBetween(a, b);
    const idx = new ObstacleIndex([
      { id: "a", rect: a },
      { id: "b", rect: b },
    ]);
    // the middle of the route (between the stubs) stays out of both
    expect(idx.hits(r.points.slice(1, -1), new Set())).toBe(0);
  });
  it("uses the slots it is given, so links on one side do not share a line", () => {
    const a = rect(0, 0, 100, 200);
    const b = rect(400, 0, 100, 200);
    const one = routeBetween(a, b, { slotA: 0.25, slotB: 0.25 });
    const two = routeBetween(a, b, { slotA: 0.75, slotB: 0.75 });
    expect(one.points[0].y).toBe(50);
    expect(two.points[0].y).toBe(150);
  });
  it("is deterministic", () => {
    const a = rect(0, 0);
    const b = rect(333, 211);
    expect(routeBetween(a, b)).toEqual(routeBetween(a, b));
  });
});

describe("ObstacleIndex", () => {
  const idx = new ObstacleIndex([
    { id: "x", rect: rect(100, 100) },
    { id: "far", rect: rect(5000, 5000) },
  ]);
  it("counts the obstacles a polyline crosses", () => {
    expect(idx.hits([{ x: 0, y: 130 }, { x: 400, y: 130 }], new Set())).toBe(1);
    expect(idx.hits([{ x: 0, y: 10 }, { x: 400, y: 10 }], new Set())).toBe(0);
  });
  it("ignores the ones it is told to, and a line that only touches an edge", () => {
    expect(idx.hits([{ x: 0, y: 130 }, { x: 400, y: 130 }], new Set(["x"]))).toBe(0);
    expect(idx.hits([{ x: 0, y: 100 }, { x: 400, y: 100 }], new Set())).toBe(0);
  });
});

describe("roundedPath", () => {
  it("is a plain line for two points", () => {
    expect(roundedPath([{ x: 0, y: 0 }, { x: 100, y: 0 }], 10)).toBe("M0 0L100 0");
  });
  it("rounds every corner with a quadratic curve", () => {
    const d = roundedPath([{ x: 0, y: 0 }, { x: 100, y: 0 }, { x: 100, y: 100 }], 10);
    expect(d).toBe("M0 0L90 0Q100 0 100 10L100 100");
  });
  it("shrinks the radius to fit short segments", () => {
    const d = roundedPath([{ x: 0, y: 0 }, { x: 10, y: 0 }, { x: 10, y: 100 }], 40);
    expect(d).toBe("M0 0L5 0Q10 0 10 5L10 100");
  });
});

describe("endMarks", () => {
  const route = { points: [{ x: 100, y: 30 }, { x: 300, y: 30 }], startDir: { x: 1, y: 0 }, endDir: { x: -1, y: 0 } };
  it("puts an arrowhead on the parent end, pointing at the table", () => {
    const d = endMarks(route, "many", 10).parent;
    // wings behind the tip (to the left of x = 300 on a line arriving from the left)
    expect(d).toBe("M290 24L300 30L290 36");
  });
  it("puts a crow's foot on the child end of a one-to-many link", () => {
    const d = endMarks(route, "many", 10).child;
    // three prongs from the line, fanning to the table's edge at x = 100
    expect(d).toBe("M100 24L110 30L100 36M110 30L100 30");
  });
  it("puts a single bar on the child end of a one-to-one link", () => {
    expect(endMarks(route, "one", 10).child).toBe("M106 24L106 36");
  });
  it("has no child mark for a view or trigger dependency", () => {
    expect(endMarks(route, "", 10).child).toBe("");
    expect(endMarks(route, "", 10).parent).not.toBe("");
  });
});

// ---- the router over a scene ---------------------------------------------

const node = (id: string, x: number, y: number, o: Partial<SceneNode> = {}): SceneNode => ({
  id, kind: "table", parent: null, label: id, x, y, w: 100, h: 60,
  anchor_x: x, anchor_y: y, rel_x: x, rel_y: y, collapsed: false,
  table_count: null, group_count: null, object_count: null, preview: [], fill: null, text_color: null, ...o,
});
const scene = (nodes: SceneNode[], links: Scene["links"]): Scene => ({ layout: "m", nodes, label_color: "#000", hidden: [], links });
const link = (from: string, to: string, name = "fk", cardinality = "many") => ({ from, to, kind: "fk", name, cardinality });

describe("LinkRouter", () => {
  it("spreads the links that share a side along it, in the order of the tables they go to", () => {
    const s = scene(
      [node("p", 0, 0, { h: 300 }), node("c1", 400, 0), node("c2", 400, 120), node("c3", 400, 240)],
      [link("c3", "p", "a"), link("c1", "p", "b"), link("c2", "p", "c")],
    );
    const router = new LinkRouter(s);
    const ys = ["b", "c", "a"].map((name) => router.route(s.links.find((l) => l.name === name)!)!.points.at(-1)!.y);
    // all arrive on p's right side (x = 100), top to bottom in the order c1, c2, c3
    expect(ys[0]).toBeLessThan(ys[1]);
    expect(ys[1]).toBeLessThan(ys[2]);
    expect(new Set(ys).size).toBe(3);
  });
  it("ends a link at the collapsed Group that hides one of its tables", () => {
    const s = scene([node("a", 0, 0), node("tile", 600, 0)], [{ ...link("a", "hidden"), to_box: "tile" }]);
    const r = new LinkRouter(s).route(s.links[0])!;
    expect(r).not.toBeNull();
    expect(r.points.at(-1)!.x).toBe(600); // the tile's left side
  });
  it("gives every route right angles and caches it", () => {
    const s = scene([node("a", 0, 0), node("b", 500, 300)], [link("a", "b")]);
    const router = new LinkRouter(s);
    const r = router.route(s.links[0])!;
    expect(orthogonal(r.points)).toBe(true);
    expect(router.route(s.links[0])).toBe(r);
  });
  it("avoids tables in the way when asked to", () => {
    const s = scene([node("a", 0, 0), node("b", 700, 0), node("wall", 300, -60, { h: 180 })], [link("a", "b")]);
    const plain = new LinkRouter(s, { avoid: false }).route(s.links[0])!;
    const smart = new LinkRouter(s, { avoid: true }).route(s.links[0])!;
    const idx = new ObstacleIndex([{ id: "wall", rect: rect(300, -60, 100, 180) }]);
    expect(idx.hits(plain.points, new Set())).toBeGreaterThan(0);
    expect(idx.hits(smart.points, new Set())).toBe(0);
  });
  it("skips a link whose table is not in the scene", () => {
    const s = scene([node("a", 0, 0)], [link("a", "ghost")]);
    expect(new LinkRouter(s).route(s.links[0])).toBeNull();
  });
  it("re-routes a link for tables that are being dragged", () => {
    const s = scene([node("a", 0, 0), node("b", 400, 0)], [link("a", "b")]);
    const router = new LinkRouter(s);
    const moved = router.routeMoved(s.links[0], (id) => (id === "b" ? { x: 400, y: 300, w: 100, h: 60 } : undefined))!;
    expect(moved.points.at(-1)).toEqual({ x: 400, y: 330 });
    expect(orthogonal(moved.points)).toBe(true);
  });
});

describe("indicator sizes", () => {
  const px = (f: (s: number) => number, s: number) => f(s) * s;
  it("grow with the zoom, but slower, and stay within limits on screen", () => {
    expect(px(markSize, 0.05)).toBeCloseTo(6);
    expect(px(markSize, 1)).toBeCloseTo(11);
    expect(px(markSize, 10)).toBeCloseTo(22);
    expect(px(markSize, 4)).toBeGreaterThan(px(markSize, 1));
    expect(px(cornerRadius, 0.05)).toBeCloseTo(4);
    expect(px(cornerRadius, 20)).toBeCloseTo(16);
  });
});

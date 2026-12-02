import { describe, expect, it } from "vitest";
import type { Scene } from "../generated/Scene";
import type { SceneNode } from "../generated/SceneNode";
import { planPrint, sceneTheme, WARN_PAGES, type PrintOptions } from "./plan";
import { scopeScene } from "./scope";

const node = (o: Partial<SceneNode>): SceneNode => ({
  id: "n",
  kind: "table",
  parent: null,
  label: "Node",
  x: 0,
  y: 0,
  w: 192,
  h: 80,
  anchor_x: 0,
  anchor_y: 0,
  rel_x: 0,
  rel_y: 0,
  collapsed: false,
  table_count: null,
  group_count: null,
  object_count: null,
  preview: [],
  fill: null, text_color: null,
  ...o,
});

/** `groups` Groups side by side, each a grid of `per` x `per` Tables. */
function bigScene(groups: number, per: number): Scene {
  const nodes: SceneNode[] = [];
  const span = per * 240 + 40;
  for (let g = 0; g < groups; g++) {
    nodes.push(node({ id: `g${g}`, kind: "group", x: g * (span + 100), y: 0, w: span, h: span, table_count: per * per }));
    for (let i = 0; i < per * per; i++) {
      nodes.push(
        node({ id: `t${g}_${i}`, parent: `g${g}`, x: g * (span + 100) + 20 + (i % per) * 240, y: 40 + Math.floor(i / per) * 120 }),
      );
    }
  }
  return { layout: null, nodes, label_color: "#000", hidden: [], links: [] };
}

const opts: PrintOptions = { paper: "A4", orientation: "portrait", scale: 1.34, theme: "light" };

describe("print plan", () => {
  it("counts the overview page plus every numbered tile", () => {
    const p = planPrint(scopeScene(bigScene(1, 3), null), opts);
    expect(p.pageCount).toBe(1 + p.numbering.pages.length);
  });

  it("shows a warning for a very large page count, and narrowing the scope clears it", () => {
    const scene = bigScene(10, 8);
    const all = planPrint(scopeScene(scene, null), opts);
    expect(all.pageCount).toBeGreaterThan(WARN_PAGES);
    expect(all.warnings.map((w) => w.code)).toContain("KP1710");

    const one = planPrint(scopeScene(scene, "g0"), opts);
    expect(one.pageCount).toBeLessThan(all.pageCount);
    expect(one.pageCount).toBeLessThanOrEqual(WARN_PAGES);
    expect(one.warnings.map((w) => w.code)).not.toContain("KP1710");
  });

  it("warns when a lowered scale prints text under 10 pt, and not at the suggested scale", () => {
    const scope = scopeScene(bigScene(1, 2), null);
    expect(planPrint(scope, { ...opts, scale: 0.3 }).warnings.map((w) => w.code)).toContain("KP1711");
    expect(planPrint(scope, opts).warnings.map((w) => w.code)).not.toContain("KP1711");
  });

  it("warns about ink for a dark print theme only", () => {
    const scope = scopeScene(bigScene(1, 2), null);
    expect(planPrint(scope, { ...opts, theme: "dark" }).warnings.map((w) => w.code)).toContain("KP1712");
    expect(planPrint(scope, opts).warnings.map((w) => w.code)).not.toContain("KP1712");
  });

  it("has no ink warning for greyscale, and draws it from the light scene", () => {
    const scope = scopeScene(bigScene(1, 2), null);
    expect(planPrint(scope, { ...opts, theme: "greyscale" }).warnings.map((w) => w.code)).not.toContain("KP1712");
    expect(sceneTheme("light")).toBe("light");
    expect(sceneTheme("greyscale")).toBe("light");
    expect(sceneTheme("dark")).toBe("dark");
  });

  it("plans a 5,000 Table Project in well under a second", () => {
    const scope = scopeScene(bigScene(50, 10), null);
    expect(scope.tables).toBe(5000);
    const t = performance.now();
    const p = planPrint(scope, opts);
    expect(performance.now() - t).toBeLessThan(500);
    expect(p.pageCount).toBeGreaterThan(WARN_PAGES);
  });

  it("a smaller scale gives fewer pages and landscape A3 fewer than portrait A4", () => {
    const scope = scopeScene(bigScene(4, 6), null);
    const base = planPrint(scope, opts).pageCount;
    expect(planPrint(scope, { ...opts, scale: 0.5 }).pageCount).toBeLessThan(base);
    expect(planPrint(scope, { ...opts, paper: "A3", orientation: "landscape" }).pageCount).toBeLessThan(base);
  });
});

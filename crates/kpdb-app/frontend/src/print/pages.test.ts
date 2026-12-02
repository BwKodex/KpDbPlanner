import { describe, expect, it } from "vitest";
import type { Scene } from "../generated/Scene";
import type { SceneNode } from "../generated/SceneNode";
import type { TableFields } from "../generated/TableFields";
import { renderPages } from "./pages";
import { planPrint, type PrintOptions } from "./plan";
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

const scene: Scene = {
  layout: null,
  label_color: "#1f2328",
  hidden: [],
  nodes: [
    node({ id: "g", kind: "group", label: "Billing", x: 0, y: 0, w: 2000, h: 1000, table_count: 3, fill: "#dde6f5" }),
    node({ id: "t1", parent: "g", label: "Invoice", x: 40, y: 60 }),
    node({ id: "t2", parent: "g", label: "Payment", x: 1700, y: 60 }),
    node({ id: "t3", parent: "g", label: "Customer", x: 40, y: 800 }),
  ],
  links: [{ from: "t1", to: "t2", kind: "fk", name: "", cardinality: "many" }],
};
const opts: PrintOptions = { paper: "A4", orientation: "landscape", scale: 1.34, theme: "light" };
const fieldsFor = async (ids: string[]): Promise<TableFields[]> =>
  ids.map((id) => ({
    id,
    fields: [{ id: "id", type_label: "integer", nullable: false, identity: true, primary_key: true }],
  }));

async function render(o = opts, scope = scopeScene(scene, null)) {
  const plan = planPrint(scope, o);
  const pages = await renderPages(scope, plan, o, fieldsFor, "Billing demo");
  return { plan, pages };
}
const all = (s: string, re: RegExp) => [...s.matchAll(re)];

describe("rendered pages", () => {
  it("starts with the overview, then one page per numbered tile", async () => {
    const { plan, pages } = await render();
    expect(pages.length).toBe(plan.pageCount);
    expect(pages[0].kind).toBe("overview");
    expect(pages.slice(1).every((p) => p.kind === "tile")).toBe(true);
    expect(plan.pageCount).toBeGreaterThan(2);
  });

  it("the overview's page numbers are exactly the footers' page numbers", async () => {
    const { pages, plan } = await render();
    const overview = pages[0].html;
    const onMap = all(overview, /data-map-page="(\d+)" data-row="(\d+)" data-col="(\d+)"/g).map((m) => [+m[1], +m[2], +m[3]]);
    const inFooters = pages.slice(1).map((p) => {
      const m = /data-footer-page="(\d+)" data-row="(\d+)" data-col="(\d+)"/.exec(p.html)!;
      return [+m[1], +m[2], +m[3]];
    });
    expect(onMap).toEqual(inFooters);
    expect(onMap.map((r) => r[0])).toEqual(plan.numbering.pages.map((p) => p.page));
  });

  it("footers say page, row and column in words", async () => {
    const { pages, plan } = await render();
    const f = pages[1].html;
    expect(f).toContain(`Page 1 of ${plan.numbering.pages.length}`);
    expect(f).toMatch(/Row \d+ of \d+/);
    expect(f).toMatch(/Column \d+ of \d+/);
  });

  it("every tile page has alignment marks and names its neighbours in the overlap", async () => {
    const { pages } = await render();
    expect(all(pages[1].html, /class="reg-mark"/g).length).toBe(4);
    expect(pages[1].html).toMatch(/class="edge-label"[^>]*>p\. \d+ →/);
  });

  it("draws only what is on the tile: the far Table is on a later page", async () => {
    const { pages } = await render();
    expect(pages[1].html).toContain("Invoice");
    expect(pages[1].html).not.toContain("Payment");
    expect(pages.some((p) => p.kind === "tile" && p.html.includes("Payment"))).toBe(true);
  });

  it("places each tile's diagram at its own offset, so neighbours show the same ground in the overlap", async () => {
    const { pages, plan } = await render();
    const s = opts.scale;
    const [a, b] = plan.numbering.pages;
    const shift = (html: string) => /class="diagram" transform="translate\((-?[\d.]+) (-?[\d.]+)\)/.exec(html)!;
    expect(+shift(pages[1].html)[1]).toBeCloseTo(-a.x * s, 1);
    expect(+shift(pages[2].html)[1]).toBeCloseTo(-b.x * s, 1);
    // page 2 starts (content width - overlap) of paper to the right of page 1
    expect(b.x - a.x).toBeCloseTo((plan.layout.content.w - plan.overlap) / s, 6);
  });

  it("shows Field rows at the suggested scale, fetching them for the tile", async () => {
    const { pages } = await render();
    expect(pages[1].html).toMatch(/class="field pk"/);
  });

  it("uses the light page style whatever the app theme, unless dark is asked for", async () => {
    const light = (await render()).pages[1].html;
    expect(light).toContain('data-print-theme="light"');
    const dark = (await render({ ...opts, theme: "dark" })).pages[1].html;
    expect(dark).toContain('data-print-theme="dark"');
    const grey = (await render({ ...opts, theme: "greyscale" })).pages[1].html;
    expect(grey).toContain('data-print-theme="greyscale"');
  });

  it("titles every page with the scope name", async () => {
    const { pages } = await render();
    expect(pages[0].html).toContain("Billing demo");
    expect(pages[1].html).toContain("Billing demo");
  });
});

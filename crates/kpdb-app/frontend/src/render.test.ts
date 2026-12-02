import { describe, expect, it } from "vitest";
import { renderScene, sceneBounds } from "./render";
import type { Scene } from "./generated/Scene";
import type { SceneNode } from "./generated/SceneNode";

const node = (o: Partial<SceneNode>): SceneNode => ({
  id: "n",
  kind: "table",
  parent: null,
  label: "Node",
  x: 0,
  y: 0,
  w: 100,
  h: 50,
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
const scene = (nodes: SceneNode[]): Scene => ({ layout: "main", nodes, label_color: "#112233", hidden: [], links: [] });

describe("renderScene", () => {
  it("draws every node with its id, in order, and marks the selected one", () => {
    const svg = renderScene(scene([node({ id: "g", kind: "group" }), node({ id: "t" })]), "t", 1);
    expect(svg.indexOf('data-id="g"')).toBeLessThan(svg.indexOf('data-id="t"'));
    expect(svg).toContain('class="node table selected"');
    expect(svg).toContain('class="node group"');
  });

  it("escapes labels", () => {
    const svg = renderScene(scene([node({ label: `<b>"x" & y</b>` })]), null, 1);
    expect(svg).not.toContain("<b>");
    expect(svg).toContain("&lt;b&gt;&quot;x&quot; &amp; y&lt;/b&gt;");
  });

  it("uses the Group fill and label colour from the core", () => {
    const svg = renderScene(scene([node({ id: "g", kind: "group", fill: "#abcdef" })]), null, 1);
    expect(svg).toContain('fill="#abcdef"');
    expect(svg).toContain('fill="#112233"');
  });

  it("drops Table names when zoomed out too far to read them, but keeps Group titles", () => {
    const s = scene([node({ id: "g", kind: "group", label: "Billing" }), node({ label: "Invoice" })]);
    const far = renderScene(s, null, 0.05);
    expect(far).not.toContain("Invoice");
    expect(far).toContain("Billing");
    expect(renderScene(s, null, 1)).toContain("Invoice");
  });

  it("shows the Table count on Groups", () => {
    const svg = renderScene(scene([node({ id: "g", kind: "group", table_count: 12 })]), null, 1);
    expect(svg).toContain("12");
  });
});

describe("sceneBounds", () => {
  it("is the union of the nodes, or null when empty", () => {
    expect(sceneBounds(scene([]))).toBeNull();
    const b = sceneBounds(scene([node({ x: -10, y: 5, w: 20, h: 10 }), node({ x: 100, y: 100, w: 50, h: 50 })]));
    expect(b).toEqual({ x: -10, y: 5, w: 160, h: 145 });
  });
});

import { describe, expect, it } from "vitest";
import { drawFrame } from "../canvas/draw";
import type { Scene } from "../generated/Scene";
import type { SceneNode } from "../generated/SceneNode";

const node = (id: string): SceneNode => ({
  id,
  kind: "table",
  parent: null,
  label: id,
  x: id === "customer" ? 0 : 300,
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
});
const scene: Scene = {
  layout: "main",
  nodes: [node("customer"), node("invoice")],
  label_color: "#000000",
  hidden: [],
  links: [],
};
const frame = (scale: number, highlight?: ReadonlySet<string>) =>
  drawFrame({
    scene,
    viewport: { scale, tx: 0, ty: 0 },
    size: { w: 1000, h: 800 },
    selectedId: null,
    fields: new Map(),
    highlight,
  }).html;

// the class is on the element carrying the Id, at every level of detail
const marked = (html: string, id: string) =>
  new RegExp(`class="[^"]*changed-ext[^"]*" data-id="${id}"`).test(html);

describe("highlighting externally changed Objects on the canvas", () => {
  it("marks exactly the given Objects, as boxes and as full tables", () => {
    for (const scale of [0.1, 1]) {
      const html = frame(scale, new Set(["invoice"]));
      expect(marked(html, "invoice")).toBe(true);
      expect(marked(html, "customer")).toBe(false);
    }
  });

  it("draws as before without a highlight set", () => {
    expect(frame(1)).not.toContain("changed-ext");
  });
});

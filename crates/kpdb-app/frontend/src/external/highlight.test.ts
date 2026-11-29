import { describe, expect, it } from "vitest";
import { renderScene } from "../render";
import type { Scene } from "../generated/Scene";

const node = (id: string) => ({
  id,
  kind: "table",
  parent: null,
  label: id,
  x: 0,
  y: 0,
  w: 100,
  h: 40,
  collapsed: false,
  table_count: null,
  fill: null,
});
const scene: Scene = { layout: null, nodes: [node("customer"), node("invoice")], label_color: "#000000" };

describe("highlighting externally changed Objects on the canvas", () => {
  it("marks exactly the given Objects", () => {
    const svg = renderScene(scene, null, 1, new Set(["invoice"]));
    expect(svg).toMatch(/class="node table changed-ext" data-id="invoice"/);
    expect(svg).not.toMatch(/changed-ext" data-id="customer"/);
  });

  it("draws as before without a highlight set", () => {
    expect(renderScene(scene, null, 1)).not.toContain("changed-ext");
  });
});

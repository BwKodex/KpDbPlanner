import { describe, expect, it } from "vitest";
import type { Scene } from "../generated/Scene";
import type { SceneNode } from "../generated/SceneNode";
import { scopeScene } from "./scope";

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
const group = (o: Partial<SceneNode>) => node({ kind: "group", table_count: 0, ...o });

const scene: Scene = {
  layout: null,
  label_color: "#000000",
  hidden: [],
  nodes: [
    group({ id: "a", x: 0, y: 0, w: 500, h: 400 }),
    group({ id: "a1", parent: "a", x: 20, y: 40, w: 300, h: 200 }),
    node({ id: "t1", parent: "a1", x: 30, y: 80 }),
    node({ id: "t2", parent: "a", x: 350, y: 60 }),
    group({ id: "b", x: 1000, y: 0, w: 400, h: 300 }),
    node({ id: "t3", parent: "b", x: 1010, y: 40 }),
  ],
  links: [
    { from: "t1", to: "t2", kind: "fk", name: "", cardinality: "many" },
    { from: "t2", to: "t3", kind: "fk", name: "", cardinality: "many" },
  ],
};

describe("print scope", () => {
  it("the whole Project is every node, bounded with padding", () => {
    const s = scopeScene(scene, null);
    expect(s.scene.nodes.length).toBe(6);
    expect(s.bounds).toEqual({ x: -24, y: -24, w: 1400 + 48, h: 400 + 48 });
    expect(s.tables).toBe(3);
  });

  it("a Group is its whole subtree, sub-Groups included, and nothing else", () => {
    const s = scopeScene(scene, "a");
    expect(s.scene.nodes.map((n) => n.id)).toEqual(["a", "a1", "t1", "t2"]);
    expect(s.bounds).toEqual({ x: -24, y: -24, w: 548, h: 448 });
    expect(s.tables).toBe(2);
  });

  it("keeps only the links with both ends inside the scope", () => {
    expect(scopeScene(scene, "a").scene.links).toEqual([{ from: "t1", to: "t2", kind: "fk", name: "", cardinality: "many" }]);
  });

  it("is empty, not a crash, for a Group that is not drawn", () => {
    const s = scopeScene(scene, "missing");
    expect(s.scene.nodes).toEqual([]);
    expect(s.bounds.w).toBeGreaterThan(0);
  });
});

import { describe, expect, it } from "vitest";
import type { Scene } from "../../generated/Scene";
import type { SceneNode } from "../../generated/SceneNode";
import { deepestGroupAt, fieldRowAt, marqueeIds, topLevelIds } from "./geometry";

const node = (o: Partial<SceneNode>): SceneNode => ({
  id: "n",
  kind: "table",
  parent: null,
  label: "N",
  x: 0,
  y: 0,
  w: 100,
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
  fill: null,
  ...o,
});

const scene: Scene = {
  layout: "main",
  label_color: "#000",
  hidden: [],
  links: [],
  nodes: [
    node({ id: "outer", kind: "group", x: 0, y: 0, w: 1000, h: 800 }),
    node({ id: "inner", kind: "group", parent: "outer", x: 100, y: 100, w: 400, h: 300 }),
    node({ id: "a", parent: "inner", x: 120, y: 140 }),
    node({ id: "b", parent: "outer", x: 600, y: 140 }),
    node({ id: "loose", x: 1200, y: 0 }),
  ],
};

describe("deepestGroupAt", () => {
  it("finds the innermost Group under the point", () => {
    expect(deepestGroupAt(scene, { x: 150, y: 150 }, new Set())).toBe("inner");
    expect(deepestGroupAt(scene, { x: 700, y: 500 }, new Set())).toBe("outer");
  });
  it("is the root (null) outside every Group", () => {
    expect(deepestGroupAt(scene, { x: 1300, y: 500 }, new Set())).toBeNull();
  });
  it("never offers a Group that is being moved, or sits inside what is being moved", () => {
    expect(deepestGroupAt(scene, { x: 150, y: 150 }, new Set(["inner"]))).toBe("outer");
    expect(deepestGroupAt(scene, { x: 150, y: 150 }, new Set(["outer"]))).toBeNull();
  });
});

describe("topLevelIds", () => {
  it("drops nodes whose Group is selected too, so a Group moves its contents once", () => {
    expect(topLevelIds(scene, ["inner", "a", "b"])).toEqual(["inner", "b"]);
    expect(topLevelIds(scene, ["a", "b"])).toEqual(["a", "b"]);
  });
});

describe("marqueeIds", () => {
  it("selects Tables the rectangle touches and Groups it fully encloses", () => {
    const ids = marqueeIds(scene, { x: 110, y: 110 }, { x: 650, y: 200 });
    expect(ids.sort()).toEqual(["a", "b"]);
    const all = marqueeIds(scene, { x: -10, y: -10 }, { x: 1050, y: 850 });
    expect(all.sort()).toEqual(["a", "b", "inner", "outer"]);
  });
  it("works from any corner", () => {
    expect(marqueeIds(scene, { x: 650, y: 200 }, { x: 110, y: 110 }).sort()).toEqual(["a", "b"]);
  });
});

describe("fieldRowAt", () => {
  const t = node({ id: "t", x: 100, y: 100, h: 32 + 3 * 24 });
  it("maps a world y to a Field row below the 32px header", () => {
    expect(fieldRowAt(t, 110, 3)).toBeNull();
    expect(fieldRowAt(t, 100 + 32 + 5, 3)).toBe(0);
    expect(fieldRowAt(t, 100 + 32 + 24 * 2 + 1, 3)).toBe(2);
    expect(fieldRowAt(t, 100 + 32 + 24 * 3 + 1, 3)).toBeNull();
  });
});

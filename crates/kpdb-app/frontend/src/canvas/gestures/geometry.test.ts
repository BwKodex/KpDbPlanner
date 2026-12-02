import { describe, expect, it } from "vitest";
import type { Scene } from "../../generated/Scene";
import type { SceneNode } from "../../generated/SceneNode";
import { deepestGroupAt, dropTarget, fieldRowAt, marqueeIds, topLevelIds } from "./geometry";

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
  fill: null, text_color: null,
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


describe("dropTarget", () => {
  // g (0..800 x 0..600) and g2 (900..1400 x 0..600), as in the canvas tests
  const grp = (id: string, x: number, w: number): SceneNode => ({
    id, kind: "group", parent: null, label: id, x, y: 0, w, h: 600, anchor_x: x, anchor_y: 0, rel_x: x, rel_y: 0,
    collapsed: false, table_count: 0, group_count: 0, object_count: 0, preview: [], fill: null, text_color: null,
  });
  const scene: Scene = { layout: "main", label_color: "#000", hidden: [], links: [], nodes: [grp("g", 0, 800), grp("g2", 900, 500)] };

  it("is the Group under the pointer", () => {
    expect(dropTarget(scene, { x: 1000, y: 300 }, new Set(["t"]), ["g"], 40)).toBe("g2");
  });
  it("is nothing to do when every Table is already in that Group", () => {
    expect(dropTarget(scene, { x: 100, y: 300 }, new Set(["t"]), ["g"], 40)).toBeUndefined();
  });
  it("keeps a Table in its Group when it is dropped a little outside it, the Group growing around it", () => {
    expect(dropTarget(scene, { x: 830, y: 300 }, new Set(["t"]), ["g"], 40)).toBeUndefined();
  });
  it("moves it to the Project root when dropped clearly outside every Group", () => {
    expect(dropTarget(scene, { x: 1500, y: 300 }, new Set(["t"]), ["g"], 40)).toBeNull();
  });
  it("leaves a Table that is already at the root alone on empty space", () => {
    expect(dropTarget(scene, { x: 1500, y: 300 }, new Set(["t"]), [null], 40)).toBeUndefined();
  });
  it("uses the margin of any Group a dragged Table came from", () => {
    expect(dropTarget(scene, { x: 1420, y: 300 }, new Set(["a", "b"]), ["g", "g2"], 40)).toBeUndefined();
  });
});

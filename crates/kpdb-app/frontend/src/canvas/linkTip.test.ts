import { describe, expect, it } from "vitest";
import type { LinkDetails } from "../generated/LinkDetails";
import type { Scene } from "../generated/Scene";
import type { SceneNode } from "../generated/SceneNode";
import { describeLink, nearestLink } from "./linkTip";

const node = (id: string, x: number, y: number): SceneNode => ({
  id,
  kind: "table",
  parent: null,
  label: id,
  x,
  y,
  w: 100,
  h: 100,
  anchor_x: x,
  anchor_y: y,
  rel_x: x,
  rel_y: y,
  collapsed: false,
  table_count: null,
  group_count: null,
  object_count: null,
  preview: [],
  fill: null, text_color: null,
});
// a at (0..100), b at (400..500), c at (0..100, 400..500): centres (50,50), (450,50), (50,450)
const scene: Scene = {
  layout: "main",
  nodes: [node("a", 0, 0), node("b", 400, 0), node("c", 0, 400)],
  label_color: "#000",
  hidden: [],
  links: [
    { from: "a", to: "b", kind: "fk", name: "fk_ab", cardinality: "many" },
    { from: "a", to: "c", kind: "view", name: "", cardinality: "many" },
  ],
};

describe("nearestLink on routed lines", () => {
  it("follows the bends of the line, not the straight way between the tables", () => {
    const s: Scene = {
      ...scene,
      nodes: [node("a", 0, 0), node("b", 400, 300)],
      links: [{ from: "a", to: "b", kind: "fk", name: "x", cardinality: "many" }],
    };
    // the straight centre-to-centre line would pass (225, 175); the routed one bends at x = 250
    expect(nearestLink(s, { x: 250, y: 200 }, 4)?.name).toBe("x");
    expect(nearestLink(s, { x: 200, y: 140 }, 4)).toBeNull();
  });
});

describe("nearestLink", () => {
  it("finds the link whose line passes close to the pointer", () => {
    expect(nearestLink(scene, { x: 250, y: 53 }, 6)?.name).toBe("fk_ab");
    expect(nearestLink(scene, { x: 52, y: 250 }, 6)?.kind).toBe("view");
  });
  it("finds nothing farther than the tolerance, or beyond a line's end", () => {
    expect(nearestLink(scene, { x: 250, y: 80 }, 6)).toBeNull();
    expect(nearestLink(scene, { x: 600, y: 50 }, 6)).toBeNull();
  });
  it("prefers the nearer of two lines", () => {
    // near the shared end at a: both lines are within tolerance; the pointer sits on the view link
    expect(nearestLink(scene, { x: 50, y: 150 }, 12)?.kind).toBe("view");
  });
  it("ignores a link whose end is not in the scene", () => {
    const s = { ...scene, links: [{ from: "a", to: "zz", kind: "fk", name: "x", cardinality: "many" }] };
    expect(nearestLink(s, { x: 50, y: 50 }, 50)).toBeNull();
  });
});

const end = (o: Partial<LinkDetails["from"]>): LinkDetails["from"] => ({
  id: "x",
  label: "X",
  kind: "table",
  role: "child",
  columns: [],
  ...o,
});

describe("describeLink", () => {
  it("names the foreign key, the child and the parent with their columns", () => {
    const d: LinkDetails = {
      kind: "fk",
      name: "fk_customer",
      from: end({ id: "invoice", label: "Invoice", role: "child", columns: ["customer_id"] }),
      to: end({ id: "customer", label: "Customer", role: "parent", columns: ["id"] }),
      on_delete: "cascade",
      on_update: null,
      relationship: "one-to-many",
      optional: true,
    };
    const t = describeLink(d);
    expect(t.title).toBe("Foreign key fk_customer");
    expect(t.lines).toEqual([
      "Child: Invoice (customer_id)",
      "Parent: Customer (id)",
      "One parent, many children · child may have no parent",
      "On delete: cascade",
    ]);
  });
  it("says one-to-one and required when the child columns are unique and not null", () => {
    const d: LinkDetails = {
      kind: "fk",
      name: "fk_p",
      from: end({ label: "Profile", columns: ["user_id"] }),
      to: end({ label: "User", role: "parent", columns: ["id"] }),
      on_delete: null,
      on_update: "restrict",
      relationship: "one-to-one",
      optional: false,
    };
    expect(describeLink(d).lines).toEqual([
      "Child: Profile (user_id)",
      "Parent: User (id)",
      "One parent, at most one child · child requires a parent",
      "On update: restrict",
    ]);
  });
  it("explains view dependencies and triggers", () => {
    const view: LinkDetails = {
      kind: "view",
      name: null,
      from: end({ label: "Open invoices", kind: "view", role: "view" }),
      to: end({ label: "Invoice", role: "reads from" }),
      on_delete: null,
      on_update: null,
      relationship: null,
      optional: null,
    };
    expect(describeLink(view)).toEqual({
      title: "View dependency",
      lines: ["View: Open invoices", "Reads from: Invoice"],
    });
    const trig: LinkDetails = { ...view, kind: "trigger", name: "audit", from: end({ label: "audit", kind: "trigger", role: "trigger" }), to: end({ label: "Invoice", role: "fires on" }) };
    expect(describeLink(trig)).toEqual({
      title: "Trigger audit",
      lines: ["Trigger: audit", "Fires on: Invoice"],
    });
  });
});

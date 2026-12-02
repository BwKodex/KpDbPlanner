import { describe, expect, it } from "vitest";
import type { FieldRow } from "../generated/FieldRow";
import type { Scene } from "../generated/Scene";
import type { SceneNode } from "../generated/SceneNode";
import { compactType, drawFrame } from "./draw";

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
const group = (o: Partial<SceneNode>) =>
  node({ kind: "group", table_count: 0, group_count: 0, object_count: 0, h: 600, w: 2000, ...o });

const scene = (nodes: SceneNode[], links: Scene["links"] = []): Scene => ({
  layout: "main",
  nodes,
  label_color: "#112233",
  hidden: [],
  links,
});

const small = scene(
  [
    group({ id: "g", label: "Billing", table_count: 2, fill: "#aabbcc" }),
    node({ id: "t1", parent: "g", label: "Invoice", x: 100, y: 100 }),
    node({ id: "t2", parent: "g", label: "Payment", x: 400, y: 100 }),
  ],
  [{ from: "t1", to: "t2", kind: "fk", name: "", cardinality: "many" }],
);
const frame = (s: Scene, scale: number, extra = {}) =>
  drawFrame({
    scene: s,
    viewport: { scale, tx: 0, ty: 0 },
    size: { w: 1000, h: 800 },
    selectedId: null,
    fields: new Map(),
    ...extra,
  });
const count = (html: string, needle: string) => html.split(needle).length - 1;

describe("level of detail", () => {
  it("draws only Groups when zoomed far out", () => {
    const f = frame(small, 0.05);
    expect(f.level).toBe("groups");
    expect(f.html).toContain('data-id="g"');
    expect(f.html).not.toContain('data-id="t1"');
    expect(f.html).toContain("Billing");
  });

  it("draws Table boxes without names, then names, then Fields", () => {
    const boxes = frame(small, 0.1);
    expect(boxes.html).toContain('data-id="t1"');
    expect(boxes.html).not.toContain("Invoice");
    const names = frame(small, 0.3);
    expect(names.html).toContain("Invoice");
    const rows: FieldRow[] = [
      { id: "number", type_label: "string(20)", nullable: false, identity: false, primary_key: true },
    ];
    const fields = frame(small, 1, { fields: new Map([["t1", rows]]) });
    expect(fields.html).toContain("number");
    expect(fields.html).toContain("string(20)");
    expect(names.html).not.toContain("number");
  });

  it("asks for the Fields of the Tables in view it has none for, only at the Fields level", () => {
    expect(frame(small, 1).needFields.sort()).toEqual(["t1", "t2"]);
    expect(frame(small, 0.3).needFields).toEqual([]);
  });

  it("draws links only once zoomed in", () => {
    expect(frame(small, 0.1).html).not.toContain('class="link');
    expect(count(frame(small, 0.3).html, 'class="link')).toBe(1);
  });

  it("keeps a Table's own body background inside a coloured Group; the colour goes on the header", () => {
    const html = frame(scene([group({ id: "g", fill: "#aabbcc" }), node({ id: "t", parent: "g", fill: "#aabbcc" })]), 1, { fields: new Map([["t", []]]) }).html;
    // the body is a pale tint of the colour (no fill attribute: the theme's body colour underneath)
    expect(html).toMatch(/<rect class="box"[^>]*rx="4" style="fill:color-mix\(in srgb, #aabbcc 22%, var\(--table-bg\)\)"\/>/);
    expect(html).toMatch(/<path class="thead"[^>]*fill="#aabbcc"/);
  });

  it("uses the label colour the scene picked for a fill, on the Table's name and the Group's title", () => {
    const html = frame(
      scene([
        group({ id: "g", label: "G", fill: "#223344", text_color: "#f0f6fc" }),
        node({ id: "t", label: "T", parent: "g", fill: "#445566", text_color: "#1f2328" }),
      ]),
      1,
      { fields: new Map([["t", [{ id: "id", type_label: "integer", primary_key: true, nullable: false }]]]) },
    ).html;
    expect(html).toMatch(/class="title"[^>]*style="fill:#f0f6fc"/);
    expect(html).toMatch(/class="name"[^>]*style="fill:#1f2328"/);
    expect(html).not.toMatch(/class="field[^"]*"[^>]*fill=/); // Fields sit on the plain body
  });

  it("gives a Group a glass sheen", () => {
    const html = frame(small, 1).html;
    expect(html).toContain('id="kp-sheen"');
    expect(html).toContain('class="sheen"');
  });

  it("draws a link as a right-angled rounded line with a mark at each end", () => {
    const html = frame(small, 1).html;
    const route = html.match(/<path class="route" d="([^"]+)"/)![1];
    expect(route).toMatch(/^M[\d. -]+(L|Q)/);
    expect(html).toContain('<path class="mark" d="M'); // arrowhead + crow's foot
    expect(html).toContain('data-name=""');
  });

  it("draws a one-to-one link with a bar, not a crow's foot", () => {
    const one = scene(small.nodes, [{ from: "t1", to: "t2", kind: "fk", name: "", cardinality: "one" }]);
    const many = frame(small, 1).html.match(/class="mark" d="([^"]+)"/)![1];
    const bar = frame(one, 1).html.match(/class="mark" d="([^"]+)"/)![1];
    expect(bar.length).toBeLessThan(many.length);
    expect((bar.match(/M/g) ?? []).length).toBe(2); // arrowhead and bar
    expect((many.match(/M/g) ?? []).length).toBe(3); // arrowhead and the two strokes of the foot
  });
});

describe("compact type labels", () => {
  it("drops option names so a type fits beside a Field name", () => {
    expect(compactType("integer(bits=32)")).toBe("integer(32)");
    expect(compactType("decimal(precision=12, scale=2)")).toBe("decimal(12,2)");
    expect(compactType("string(length=20)")).toBe("string(20)");
    expect(compactType("integer(bits=64, unsigned=true)")).toBe("integer(64,unsigned)");
    expect(compactType("uuid")).toBe("uuid");
    expect(compactType("enum<status>")).toBe("enum<status>");
  });
});

describe("viewport culling", () => {
  it("draws nothing that is off screen, and counts what it drew", () => {
    const far = node({ id: "far", parent: "g", label: "Far", x: 50_000, y: 50_000 });
    const s = scene([...small.nodes, far]);
    const f = frame(s, 0.3);
    expect(f.html).not.toContain('data-id="far"');
    expect(f.html).toContain('data-id="t1"');
    expect(f.drawn).toBe(3); // the Group and two Tables
  });

  it("follows pan and zoom", () => {
    const far = node({ id: "far", parent: "g", label: "Far", x: 5000, y: 0 });
    const s = scene([group({ id: "g", w: 9000 }), far]);
    expect(frame(s, 1).html).not.toContain("far");
    const f = drawFrame({
      scene: s,
      viewport: { scale: 1, tx: -4900, ty: 0 },
      size: { w: 1000, h: 800 },
      selectedId: null,
      fields: new Map(),
    });
    expect(f.html).toContain('data-id="far"');
  });

  it("can draw a margin around the screen so a pan does not redraw every frame", () => {
    const edge = node({ id: "edge", parent: "g", label: "Edge", x: 1100, y: 0 });
    const s = scene([group({ id: "g", w: 9000 }), edge]);
    expect(frame(s, 1).html).not.toContain("edge");
    expect(frame(s, 1, { margin: 300 }).html).toContain('data-id="edge"');
  });

  it("skips things too small to see", () => {
    const f = frame(scene([group({ id: "g", w: 2000 }), group({ id: "tiny", w: 10, h: 10 })]), 0.05);
    expect(f.html).not.toContain("tiny");
  });
});

describe("Groups", () => {
  it("draws the colour for the theme it was given, with the theme's label colour", () => {
    const f = frame(small, 0.3);
    expect(f.html).toContain('fill="#aabbcc"');
    expect(f.html).toContain('style="fill:#112233"');
  });

  it("puts the Table-count badge in the title run", () => {
    expect(frame(small, 0.3).html).toMatch(/Billing<tspan class="badge"[^>]*>\s*2<\/tspan>/);
  });

  it("moves the title from the middle to the top-left as the zoom grows", () => {
    const big = scene([group({ id: "g", w: 20000, h: 16000, label: "Billing", table_count: 5 })]);
    const pos = [0.02, 0.2, 0.5].map((s) => {
      const m = /<text class="title"[^>]* x="([-\d.]+)" y="([-\d.]+)"/.exec(frame(big, s).html)!;
      return { x: Number(m[1]), y: Number(m[2]) };
    });
    expect(pos[0].y).toBeGreaterThan(pos[1].y);
    expect(pos[1].y).toBeGreaterThan(pos[2].y);
    expect(pos[0].y).toBeGreaterThan(5000); // vertically centred in a 16,000 box
    expect(pos[2].y).toBeLessThan(32);
    expect(pos[2].x).toBeCloseTo(8, 5); // top-left once zoomed in
    expect(pos[0].x).toBeGreaterThan(1000); // not at the left edge when centred
  });

  it("draws a collapsed Group as a tile with counts and a contents preview", () => {
    const tile = group({
      id: "g",
      label: "Billing",
      collapsed: true,
      w: 192,
      h: 96,
      table_count: 12,
      group_count: 2,
      object_count: 14,
      preview: ["Invoice", "Payment", "Refund"],
    });
    const f = frame(scene([tile]), 1);
    expect(f.html).toContain('class="node group collapsed"');
    expect(f.html).toContain("12 tables");
    expect(f.html).toContain("2 groups");
    for (const p of ["Invoice", "Payment", "Refund"]) expect(f.html).toContain(p);
    // zoomed out the preview is unreadable and left out
    expect(frame(scene([tile]), 0.1).html).not.toContain("Refund");
  });

  it("keeps a container Group's title at the top while its sub-Groups are readable", () => {
    const outer = group({ id: "o", label: "Outer", w: 20000, h: 16000, group_count: 1 });
    const inner = group({ id: "i", parent: "o", label: "Inner", x: 1000, y: 1000, w: 8000, h: 6000 });
    const html = frame(scene([outer, inner]), 0.05).html;
    const outerTitle = /<text class="title"[^>]* x="([-\d.]+)"[^>]*>Outer/.exec(html)!;
    expect(Number(outerTitle[1])).toBeCloseTo(8, 5);
  });
});

describe("hit targets", () => {
  it("marks the header and title as the grab area of a Group, and escapes labels", () => {
    const s = scene([group({ id: "g", label: "A<b>" })]);
    const html = frame(s, 0.3).html;
    expect(html).toContain('data-part="header"');
    expect(html).toContain("A&lt;b&gt;");
    expect(html).not.toContain("A<b>");
  });

  it("marks the selected node", () => {
    expect(frame(small, 0.3, { selectedId: "t1" }).html).toContain('class="node table selected"');
  });
});

describe("table look", () => {
  const rows: FieldRow[] = [0, 1, 2, 3].map((i) => ({
    id: `f${i}`,
    type_label: "string",
    nullable: false,
    identity: false,
    primary_key: i === 0,
  }));
  // tall enough for all four Field rows under the 32 px header
  const tall = scene(
    [group({ id: "g", label: "Billing", table_count: 2 }), node({ id: "t1", parent: "g", label: "Invoice", x: 100, y: 100, h: 140 }), node({ id: "t2", parent: "g", label: "Payment", x: 400, y: 100 })],
    [],
  );
  const withFields = () => frame(tall, 1, { fields: new Map([["t1", rows]]) }).html;

  it("gives the header its own band, coloured by the border, with the name on it", () => {
    const html = withFields();
    expect(count(html, 'class="thead"')).toBe(2); // both tables are drawn with a name
    expect(html).toMatch(/<path class="thead"[^>]*d="M/);
  });
  it("stripes every other Field row instead of drawing lines between them", () => {
    const html = withFields();
    expect(count(html, 'class="stripe"')).toBe(2); // rows 1 and 3 of 4
    expect(html).not.toContain('class="sep"');
  });
  it("draws no stroke on rows or stripes (only the table's outline has one)", () => {
    const html = withFields();
    expect(html).toContain('class="box"');
    expect(html).not.toMatch(/class="frow"[^>]*stroke/);
  });
});
